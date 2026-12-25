"""Trains the network that comes with the app.

    python train.py check <data>...              scores it on packs it has never heard
    python train.py train <network> <data>...    trains it on everything, for `lab bundle`

Each <data> is a collection: a sample library, or an open dataset (see open/README.md).
open/compare.py then tells how well it does on collections that weren't trained on at all, which is what counts for other people.

Sample packs have no true labels, only names, and names mislead ("Break The Silence" is a vocal). So:
1. A classifier on top of CLAP, a big model that has heard far more than one library, learns from the
   names, but each pack is only ever judged by classifiers that haven't seen that pack.
2. What those say and what the names say are weighed against each other the way the app does it.
3. Voices are split into sung and spoken by what voices.py heard, since names rarely say.
   A small network of its own learns to do that: next to every other type it would get lost.
4. The app's small network learns the rest, and to describe a sound the way CLAP does, which is what
   similarity is measured with.

Some open datasets were labelled by people who listened. Their word (<data>/truth.json) is taken for it.
Half of what the network hears are altered copies (<data>/varied.f32, from `lab vary`), so that it can't
go by how one maker's packs happen to be produced.

gold.json holds files that were labelled by hand, by reading their full paths, and voices.json ones that
were labelled by looking at their spectrograms. They're never trained on. Both name files in one's own
packs, so they aren't in the repository: without them, only that part of the scores is left out. They look
like {"Maker/Pack/File.wav": ["break"]} and {"Maker/Pack/File.wav": "sung"}, with paths from <samples>.
"""
import collections, json, math, os, sys, time
import numpy as np, torch
import torch.nn.functional as F

HERE = os.path.dirname(os.path.abspath(__file__))
DEVICE = 'mps' if torch.backends.mps.is_available() else 'cuda' if torch.cuda.is_available() else 'cpu'

def by_hand(name):
    path = f'{HERE}/{name}'
    return json.load(open(path)) if os.path.exists(path) else {}

PARENTS = {
    'closed-hat': 'hat', 'open-hat': 'hat', 'hat': 'drums', 'crash': 'cymbal', 'ride': 'cymbal', 'cymbal': 'drums',
    'break': 'drum-loop', 'top-loop': 'drum-loop', 'fill': 'drum-loop', 'drum-loop': 'drums',
    'kick': 'drums', 'snare': 'drums', 'clap': 'drums', 'percussion': 'drums', 'sub': 'bass',
    'synth': 'melodic', 'keys': 'melodic', 'guitar': 'melodic', 'orchestral': 'melodic', 'sung': 'vocal', 'spoken': 'vocal', 'chop': 'vocal', 'vocoder': 'vocal',
    'riser': 'effect', 'downlifter': 'effect', 'impact': 'effect', 'reverse': 'effect', 'ambience': 'effect',
}
CLASSES = ['kick', 'snare', 'clap', 'closed-hat', 'open-hat', 'crash', 'ride', 'percussion', 'drum-loop', 'break', 'top-loop', 'fill',
           'bass', 'sub', 'synth', 'keys', 'guitar', 'orchestral', 'vocal', 'sung', 'spoken', 'chop', 'vocoder',
           'effect', 'riser', 'downlifter', 'impact', 'reverse', 'ambience']
K = len(CLASSES)
VOICES = VOCAL, SUNG, SPOKEN = [CLASSES.index(c) for c in ('vocal', 'sung', 'spoken')]
# What the judges tell apart: to them a voice is a voice.
JUDGED = [k for k in range(K) if k not in (SUNG, SPOKEN)]
WIDTH, HIDDEN, VOICE_HIDDEN, EMBEDDING, DESCRIBED = 768, 128, 64, 48, 96
# As in src/classify/model.rs.
NAME_TRUST, SIBLING_TRUST = 3., 6.
# How often an altered copy stands in for the sound itself.
VARIED = .5
# How many small networks tell sung from spoken together.
VOICE_NETS = 8


def lineage(kind):
    line = [kind]
    while line[-1] in PARENTS: line.append(PARENTS[line[-1]])
    return line


def family(kind): return PARENTS.get(kind) if PARENTS.get(kind) not in (None, 'drums') else kind


GROUPS = np.array([['drums', 'bass', 'melodic', 'vocal', 'effect'].index(lineage(c)[-1]) for c in CLASSES])
FAMILIES = np.array([family(a) for a in CLASSES])[:, None] == np.array([family(b) for b in CLASSES])[None]


class Data:
    def __init__(self, folders):
        parts = [self.read(folder) for folder in folders]
        join = lambda key: np.concatenate([part[key] for part in parts])
        self.rows = [row for part in parts for row in part['rows']]
        self.count = len(self.rows)
        self.features, self.support, self.described = join('features'), join('support'), join('described')
        # Copies by features: every collection has as many, or repeats what it has.
        self.varied = np.concatenate([part['varied'] for part in parts], 1)
        self.voices, self.listened, readable = join('voices'), join('listened'), join('readable')
        self.source = np.concatenate([[i] * len(part['rows']) for i, part in enumerate(parts)])
        self.shared = np.stack([self.support[:, FAMILIES[k]].max(1) for k in range(K)], 1)
        self.packs = np.array([f"{source}/{row['pack']}" for source, row in zip(self.source, self.rows)])
        self.form = np.array([-1 if row['form'] is None else row['form'] for row in self.rows])
        self.named = self.support.max(1) > 0
        prints = [row['print'] for row in self.rows]
        first = {}
        for i, value in enumerate(prints): first.setdefault(value, i)
        self.copy = np.array([first[value] != i for i, value in enumerate(prints)])
        gold, by_eye = by_hand('gold.json'), by_hand('voices.json')
        self.gold = {i: gold[row['path']] for i, row in enumerate(self.rows) if row['path'] in gold}
        self.by_eye = {i: CLASSES.index(by_eye[row['path']]) for i, row in enumerate(self.rows) if row['path'] in by_eye}
        # Copies of a gold file are as off limits as the file itself.
        secret = {prints[i] for i in [*self.gold, *self.by_eye]}
        self.usable = ~self.copy & readable & np.array([value not in secret for value in prints])

    def read(self, folder):
        rows = [json.loads(line) for line in open(f'{folder}/rows.jsonl')]
        count = len(rows)
        features = np.fromfile(f'{folder}/features.f32', '<f4').reshape(count, -1)
        varied = np.fromfile(f'{folder}/varied.f32', '<f4').reshape(-1, count, features.shape[1])
        kinds = json.load(open(f'{folder}/kinds.json'))
        # How strongly the names speak for each type, 0 to 1.5.
        support = np.fromfile(f'{folder}/support.f32', '<f4').reshape(count, -1)[:, [kinds.index(c) for c in CLASSES]]
        described = np.load(f'{folder}/described.npz')
        at = {path: i for i, path in enumerate(described['paths'])}
        order = np.array([at.get(row['path'], -1) for row in rows])
        voices, listened = np.zeros((count, 2), 'float32'), np.zeros(count, bool)
        if os.path.exists(f'{folder}/voices.npz'):
            heard = np.load(f'{folder}/voices.npz')
            heard = {path: pair for path, *pair in zip(heard['paths'], heard['sung'], heard['spoken'])}
            voices = np.array([heard.get(row['path'], (0., 0.)) for row in rows], 'float32')
        if os.path.exists(f'{folder}/truth.json'):
            truth = json.load(open(f'{folder}/truth.json'))
            for i, row in enumerate(rows):
                accepted = truth.get(row['path'])
                if accepted:
                    listened[i] = True
                    support[i] = [1.5 * (c in accepted) for c in CLASSES]
                    voices[i] = 'sung' in accepted, 'spoken' in accepted
        return dict(rows=rows, features=features, varied=varied, support=support, voices=voices, listened=listened,
                    described=described['described'][order].astype('float32'), readable=(order >= 0) & described['readable'][order])

    def weights(self, rows, kinds):
        """So neither big packs nor common types drown out the rest."""
        sizes = collections.Counter(zip(self.packs[rows], kinds))
        weights = np.array([sizes[pair] ** -.5 for pair in zip(self.packs[rows], kinds)])
        totals = np.bincount(kinds, weights, K) + 1e-9
        weights = weights / totals[kinds] ** .5
        return torch.tensor(weights / weights.mean(), dtype=torch.float32, device=DEVICE)

    def fuse(self, chances, rows=slice(None)):
        """What the app makes of the network's guesses and the names together."""
        shared, support = self.shared[rows], self.support[rows]
        odds = np.log(np.maximum(chances, 1e-6)) + NAME_TRUST * shared - SIBLING_TRUST * (shared - support)
        fused = np.exp(odds - odds.max(1, keepdims=True))
        # What people heard isn't up for debate, only which of the types they'd accept it is.
        fused = np.where(self.listened[rows][:, None] & (support == 0), .01 * fused, fused)
        return fused / fused.sum(1, keepdims=True)


def folds(packs, count):
    """Whole packs per fold, in about equal shares."""
    loads, fold = [0] * count, {}
    for pack, size in sorted(collections.Counter(packs).items(), key=lambda item: (-item[1], item[0])):
        fold[pack] = int(np.argmin(loads))
        loads[fold[pack]] += size
    return np.array([fold[pack] for pack in packs])


def scaler(rows):
    mean, deviation = rows.mean(0), rows.std(0) + 1e-4
    return mean, deviation, lambda x: torch.tensor(np.clip((x - mean) / deviation, -5, 5).astype('float32'), device=DEVICE)


def judge(data, train, test, seed):
    """The classifier on top of CLAP. Any type the names allow counts as right."""
    torch.manual_seed(seed)
    train = train[data.named[train] & data.usable[train]]
    _, _, scale = scaler(data.described[train])
    inputs = scale(data.described[train])
    support = data.support[train][:, JUDGED]
    allowed = torch.tensor(np.exp(5 * (support - support.max(1, keepdims=True))), device=DEVICE)
    weights = data.weights(train, support.argmax(1))
    net = torch.nn.Sequential(torch.nn.Dropout(.2), torch.nn.Linear(inputs.shape[1], 256), torch.nn.LeakyReLU(.05),
                              torch.nn.Dropout(.4), torch.nn.Linear(256, len(JUDGED))).to(DEVICE)
    optimizer = torch.optim.AdamW(net.parameters(), lr=1e-3, weight_decay=2e-2)
    epochs = 14
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimizer, 3e-3, total_steps=epochs * math.ceil(len(train) / 512))
    for _ in range(epochs):
        for batch in torch.randperm(len(train), device=DEVICE).split(512):
            chances = F.log_softmax(net(inputs[batch]), 1)
            loss = -torch.logsumexp(chances + torch.log(allowed[batch] + 1e-3), 1) - .05 * chances.mean(1)
            (loss * weights[batch]).mean().backward()
            optimizer.step(); optimizer.zero_grad(); schedule.step()
    net.eval()
    chances = np.zeros((len(test), K), 'float32')
    with torch.inference_mode(): chances[:, JUDGED] = torch.softmax(net(scale(data.described[test])), 1).cpu().numpy()
    # A voice is one of three things. This comes first, so a name that does say which can still weigh in.
    sung, spoken = data.voices[test].T
    share = np.stack([1 - np.minimum(sung + spoken, 1), sung, spoken], 1)
    chances[:, [VOCAL, SUNG, SPOKEN]] = chances[:, [VOCAL]] * share / share.sum(1, keepdims=True)
    return chances


def lessons(data, pool):
    """What the small network should say about each row of `pool`: from judges that don't know its pack, and its name."""
    fold = folds(data.packs[pool], 4)
    chances = np.zeros((data.count, K), 'float32')
    for k in range(4):
        test = pool[fold == k]
        chances[test] = (judge(data, pool[fold != k], test, 0) + judge(data, pool[fold != k], test, 9)) / 2
    return data.fuse(chances[pool], pool).astype('float32')


def describe(data, rows):
    """CLAP's descriptions, reduced to their main directions."""
    mean, deviation, _ = scaler(data.described[rows])
    scaled = torch.tensor((data.described[rows] - mean) / deviation)
    _, directions = torch.linalg.eigh(scaled.T @ scaled / len(rows))
    reduced = scaled @ directions[:, -DESCRIBED:]
    return (reduced / reduced.std(0).mean()).to(DEVICE)


class Network(torch.nn.Module):
    def __init__(self, inputs):
        super().__init__()
        self.first, self.second = torch.nn.Linear(inputs, WIDTH), torch.nn.Linear(WIDTH, HIDDEN)
        self.kinds, self.form, self.describe = torch.nn.Linear(HIDDEN, K), torch.nn.Linear(HIDDEN, 2), torch.nn.Linear(HIDDEN, DESCRIBED)

    def forward(self, x):
        drop = lambda x, share: F.dropout(x, share, self.training)
        x = drop(F.leaky_relu(self.first(drop(x, .1)), .05), .25)
        return drop(F.leaky_relu(self.second(x), .05), .1)


def learn_voices(inputs, wanted, seed):
    """Tells plain, sung and spoken voices apart. There are few of them to learn from, so how one small
    network turns out is down to luck: several are trained, and joined into one that says their average."""
    # Sung ones are the rarest, and shouldn't be given up on for that.
    weights = (wanted / wanted.sum(0) ** .5).sum(1)
    weights = weights / weights.mean()
    hear = lambda hidden: torch.nn.Sequential(torch.nn.Dropout(.2), torch.nn.Linear(inputs.shape[1], hidden), torch.nn.LeakyReLU(.05),
                                              torch.nn.Dropout(.3), torch.nn.Linear(hidden, 3)).to(inputs.device)
    nets = []
    for turn in range(VOICE_NETS):
        torch.manual_seed(1000 * seed + turn)
        net = hear(VOICE_HIDDEN)
        optimizer = torch.optim.AdamW(net.parameters(), lr=2e-3, weight_decay=5e-2)
        for _ in range(14):
            for batch in torch.randperm(len(inputs), device=inputs.device).split(128):
                (F.cross_entropy(net(inputs[batch]), wanted[batch], reduction='none') * weights[batch]).mean().backward()
                optimizer.step(); optimizer.zero_grad()
        nets.append(net)
    joined = hear(VOICE_HIDDEN * VOICE_NETS)
    with torch.no_grad():
        joined[1].weight.copy_(torch.cat([net[1].weight for net in nets]))
        joined[1].bias.copy_(torch.cat([net[1].bias for net in nets]))
        joined[4].weight.copy_(torch.cat([net[4].weight for net in nets], 1) / VOICE_NETS)
        joined[4].bias.copy_(sum(net[4].bias for net in nets) / VOICE_NETS)
    return joined.eval()


def learn(data, pool, seed=0, epochs=40):
    taught = lessons(data, pool)
    # After the judges, which set it for themselves.
    torch.manual_seed(seed)
    use = data.usable[pool]
    rows, taught = pool[use], taught[use]
    mean, deviation, scale = scaler(data.features[rows])
    inputs, wanted, described = scale(data.features[rows]), torch.tensor(taught, device=DEVICE), describe(data, rows)
    copies = torch.stack([scale(copy[rows]) for copy in data.varied])
    form = torch.tensor(data.form[rows], device=DEVICE).long()
    weights = data.weights(rows, taught.argmax(1))
    def hear_as(batch):
        """Each sound as it is, or as one of its altered copies."""
        copy = copies[torch.randint(len(copies), (len(batch),), device=DEVICE), batch]
        return torch.where(torch.rand(len(batch), 1, device=DEVICE) < VARIED, copy, inputs[batch])
    net = Network(inputs.shape[1]).to(DEVICE)
    optimizer = torch.optim.AdamW(net.parameters(), lr=3e-3, weight_decay=2e-2)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimizer, 3e-3, total_steps=epochs * math.ceil(len(rows) / 512), pct_start=.15)
    for _ in range(epochs):
        for batch in torch.randperm(len(rows), device=DEVICE).split(512):
            # Blends of two sounds stand for the blend of what's said about them.
            other = batch[torch.randperm(len(batch), device=DEVICE)]
            share = torch.distributions.Beta(.3, .3).sample((len(batch), 1)).to(DEVICE)
            share = torch.maximum(share, 1 - share)
            blend = lambda values: share * values[batch] + (1 - share) * values[other]
            hidden = net(share * hear_as(batch) + (1 - share) * hear_as(other))
            loss = (-(blend(wanted) * F.log_softmax(net.kinds(hidden), 1)).sum(1) * weights[batch]).mean()
            loss = loss + .3 * F.cross_entropy(net.form(hidden), form[batch], ignore_index=-1)
            loss = loss + 3 * ((net.describe(hidden) - blend(described)) ** 2).mean()
            loss.backward()
            optimizer.step(); optimizer.zero_grad(); schedule.step()
    net.eval()
    voices = wanted[:, VOICES].sum(1) > .3
    heard = torch.cat([inputs[voices], *(copy[voices] for copy in copies[:1])])
    net.voices = learn_voices(heard, F.normalize(wanted[voices][:, VOICES], p=1, dim=1).repeat(2, 1), seed)
    return net, (mean, deviation, scale), rows


def hear(data, net, scale, rows):
    with torch.inference_mode():
        inputs = scale(data.features[rows])
        hidden = net(inputs)
        kinds = torch.softmax(net.kinds(hidden), 1)
        kinds[:, VOICES] = kinds[:, VOICES].sum(1, keepdim=True) * torch.softmax(net.voices(inputs), 1)
        return kinds.cpu().numpy(), torch.softmax(net.form(hidden), 1)[:, 1].cpu().numpy(), hidden


def report(data, title, chances, rows):
    """Against the names (any type they allow is right) and against the files labelled by hand."""
    named = rows[data.named[rows] & ~data.copy[rows]]
    guess = chances[named].argmax(1)
    allowed = data.support[named] >= data.support[named].max(1, keepdims=True) - 1e-3
    exact = allowed[np.arange(len(named)), guess].mean()
    group = (allowed & (GROUPS[None] == GROUPS[guess][:, None])).any(1).mean()
    hits = np.zeros(2)
    gold = [i for i in rows if i in data.gold]
    for i in gold:
        # "vocal*" accepts anything within vocals.
        accepted = {c for a in data.gold[i] for c in CLASSES if (lineage(c)[-1] == a[:-1] if a.endswith('*') else c == a)}
        guessed = CLASSES[chances[i].argmax()]
        hits += guessed in accepted, lineage(guessed)[-1] in {lineage(a)[-1] for a in accepted}
    hits /= max(1, len(gold))
    print(f'{title:34} names: type {exact:.1%}, group {group:.1%} | by hand: type {hits[0]:.1%}, group {hits[1]:.1%} of {len(gold)}', flush=True)


def report_voices(data, title, chances, rows):
    eyed = {CLASSES[kind]: [i for i in rows if data.by_eye.get(i) == kind] for kind in (SUNG, SPOKEN)}
    named = {f'named {CLASSES[kind]}': [i for i in rows if data.support[i, kind] > data.support[i, VOCAL] + .1] for kind in (SUNG, SPOKEN)}
    for (what, those), kind, other in zip([*eyed.items(), *named.items()], [SUNG, SPOKEN] * 2, [SPOKEN, SUNG] * 2):
        if not those: continue
        guess = chances[those].argmax(1)
        print(f'{title:34} {what}: {(guess == kind).mean():.0%} found, {(guess == VOCAL).mean():.0%} plain vocal, '
              f'{(guess == other).mean():.0%} {CLASSES[other]}, of {len(those)}', flush=True)


def check(data):
    everything = np.arange(data.count)
    chances, loops = np.zeros((data.count, K), 'float32'), np.zeros(data.count, 'float32')
    fold = folds(data.packs, 5)
    for k in range(5):
        started, test = time.time(), np.where(fold == k)[0]
        net, (_, _, scale), _ = learn(data, np.where(fold != k)[0])
        chances[test], loops[test], _ = hear(data, net, scale, test)
        print(f'part {k + 1} of 5: {time.time() - started:.0f} s', flush=True)
    print('packs it has never heard:')
    report(data, 'by sound alone', chances, everything)
    fused = data.fuse(chances)
    report(data, 'sound and name', fused, everything)
    report_voices(data, 'by sound alone', chances, everything)
    report_voices(data, 'sound and name', fused, everything)
    known = data.form >= 0
    print(f'loop or one-shot {((loops > .5) == data.form)[known].mean():.1%}')
    named = np.where(data.named & ~data.copy)[0]
    guess, sure = chances[named].argmax(1), chances[named].max(1)
    right = (data.support[named] >= data.support[named].max(1, keepdims=True) - 1e-3)[np.arange(len(named)), guess]
    print('how often it is right by how sure it is:', ', '.join(
        f'{low:.0%}+: {right[(sure >= low) & (sure < low + .2)].mean():.0%}' for low in (.2, .4, .6, .8)))
    for source, folder in enumerate(sys.argv[2:]):
        those = data.source == source
        report(data, os.path.basename(folder.rstrip('/')), chances, np.where(those)[0])
        np.savez_compressed(f'{folder}/checked.npz', classes=CLASSES, chances=chances[those], fused=fused[those], loops=loops[those])


def train(data, out):
    net, (mean, deviation, scale), rows = learn(data, np.arange(data.count))
    report(data, 'trained on these packs, by sound', hear(data, net, scale, np.arange(data.count))[0], np.arange(data.count))
    # Similarity: the imitated description next to the hidden layer, turned so the first directions matter most.
    with torch.inference_mode():
        hidden = hear(data, net, scale, rows)[2].cpu().double()
        imitate, offset = net.describe.weight.cpu().double(), net.describe.bias.cpu().double()
        imitated = hidden @ imitate.T + offset
        a, b = 1 / (imitated.std(0).mean() * DESCRIBED ** .5), .7 / HIDDEN ** .5
        deviation_hidden = hidden.std(0) + 1e-3
        b = b / (hidden / deviation_hidden).std(0).mean()
        joined = torch.cat([imitate * a, torch.diag(b / deviation_hidden)])
        values = hidden @ joined.T
        _, directions = torch.linalg.eigh(torch.cov(values.T))
        embed = directions[:, -EMBEDDING:].flip(1).T @ joined
        centre = -(hidden @ embed.T).mean(0)
        size = (hidden @ embed.T + centre).pow(2).sum(1).mean().sqrt()
        embed, centre = embed * 2 ** .5 / size, centre * 2 ** .5 / size
    layer = lambda weights, bias: dict(inputs=weights.shape[1], weights=weights.flatten().tolist(), bias=bias.tolist())
    plain = lambda part: layer(part.weight.detach().cpu(), part.bias.detach().cpu())
    json.dump(dict(mean=mean.tolist(), scale=(1 / deviation).tolist(), classes=CLASSES, first=plain(net.first), second=plain(net.second),
                   kinds=plain(net.kinds), form=plain(net.form), voices=[plain(net.voices[1]), plain(net.voices[4])], embed=layer(embed, centre)), open(out, 'w'))


if __name__ == '__main__':
    if sys.argv[1] == 'check': check(Data(sys.argv[2:]))
    else: train(Data(sys.argv[3:]), sys.argv[2])
