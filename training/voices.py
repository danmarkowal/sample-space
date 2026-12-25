"""Tells sung from spoken voices, which names hardly ever do (about 2 minutes for 5,000 voices).

    python voices.py <samples> <data>

Reads <data>/rows.jsonl and writes <data>/voices.npz: for every file that might be a voice, how likely
it's sung and how likely it's spoken. What's neither for certain (a chopped-up word, a scream, a
breath) gets low values for both and stays a plain vocal.

Two things have to agree more or less: a network that was taught speech and singing on AudioSet, and
how much of the sound stays on a note, because singing holds its notes and speech glides through them.
They were weighed against voices.json: files labelled by looking at their spectrograms, without
knowing their names or what the network said. Only needed for training.
"""
import json, os, sys
for name in ('OMP_NUM_THREADS', 'VECLIB_MAXIMUM_THREADS', 'OPENBLAS_NUM_THREADS'): os.environ[name] = '1'
import numpy as np, torch
from torch.utils.data import DataLoader, Dataset
from transformers import ASTFeatureExtractor, ASTForAudioClassification

torch.set_num_threads(1)
MODEL = 'MIT/ast-finetuned-audioset-10-10-0.4593'
RATE = 16000
SPEECH = ['Speech', 'Male speech, man speaking', 'Female speech, woman speaking', 'Child speech, kid speaking', 'Conversation',
          'Narration, monologue', 'Shout', 'Yell']
SONG = ['Singing', 'Male singing', 'Female singing', 'Child singing', 'Choir', 'Chant', 'Synthetic singing', 'Vocal music',
        'A capella', 'Humming', 'Opera']
VOICES = ('vocal', 'sung', 'spoken', 'chop', 'vocoder')


def held(sound, hop=160, size=1024, lags=np.arange(16, 230)):
    """The share of the voiced sound that stays within .8 of a semitone for 120 ms or more."""
    if len(sound) < size: sound = np.pad(sound, (0, size - len(sound)))
    frames = np.lib.stride_tricks.sliding_window_view(sound, size)[::hop]
    frames = frames - frames.mean(1, keepdims=True)
    level = 10 * np.log10((frames ** 2).mean(1) + 1e-9)
    # Normalised autocorrelation, and the smoothest way through its four highest peaks per frame.
    matches = np.fft.irfft(np.abs(np.fft.rfft(frames, 2 * size)) ** 2)[:, :size]
    energy = np.concatenate([np.zeros((len(frames), 1)), np.cumsum(frames ** 2, 1)], 1)
    clear = 2 * matches[:, lags] / (energy[:, size - lags] + energy[:, size:size + 1] - energy[:, lags] + 1e-9)
    peaks = np.zeros_like(clear, bool)
    peaks[:, 1:-1] = (clear[:, 1:-1] > clear[:, :-2]) & (clear[:, 1:-1] >= clear[:, 2:])
    value = np.where(peaks, clear - .0006 * (lags - lags[0]), -1)
    top = np.argsort(-value, 1)[:, :4]
    take = lambda at: np.take_along_axis(clear, np.clip(at, 0, len(lags) - 1), 1)
    score, before, at, after = np.take_along_axis(value, top, 1), take(top - 1), take(top), take(top + 1)
    note = 69 + 12 * np.log2(RATE / (lags[top] + np.clip(.5 * (before - after) / (before - 2 * at + after - 1e-9), -.5, .5)) / 440)
    best, back = score[0].copy(), []
    for k in range(1, len(frames)):
        ways = best[:, None] - .035 * np.minimum(np.abs(note[k - 1][:, None] - note[k][None]), 12)
        back.append(ways.argmax(0))
        best = ways.max(0) + score[k]
    path = [best.argmax()]
    for step in back[::-1]: path.append(step[path[-1]])
    row, path = np.arange(len(frames)), np.array(path[::-1])
    note, voiced = note[row, path], (at[row, path] > .8) & (level > level.max() - 30)
    if voiced.sum() < 6: return 0.
    steady, span = np.zeros(len(note), bool), 12
    for k in range(len(note) - span):
        if voiced[k:k + span].all() and np.ptp(note[k:k + span]) < .8: steady[k:k + span] = True
    return steady.sum() / voiced.sum()


class Clips(Dataset):
    def __init__(self, folder, paths, extractor): self.folder, self.paths, self.extractor = folder, paths, extractor
    def __len__(self): return len(self.paths)
    def __getitem__(self, i):
        import soundfile, soxr
        try:
            with soundfile.SoundFile(os.path.join(self.folder, self.paths[i])) as file:
                rate = file.samplerate
                sound = file.read(int(rate * 10), dtype='float32', always_2d=True).mean(1)
            if rate != RATE: sound = soxr.resample(sound, rate, RATE, quality='MQ')
            sound = sound / max(1e-6, np.abs(sound).max())
            steady = held(sound[:8 * RATE])
        except Exception:
            sound, steady = np.zeros(RATE, 'float32'), -1.
        if len(sound) < 3 * RATE:
            # A single short word is unlike anything in AudioSet, so it's said a few times.
            sound = np.tile(np.concatenate([sound, np.zeros(RATE // 4, 'float32')]), int(np.ceil(3 * RATE / (len(sound) + RATE // 4))))
        return self.extractor(sound, sampling_rate=RATE, return_tensors='pt')['input_values'][0], float(steady)


def weigh(speech, song, steady):
    """How likely it's sung, and how likely it's spoken."""
    sigmoid = lambda x: 1 / (1 + np.exp(-x))
    lean = (np.log(song + 1e-4) - np.log(speech + 1e-4)) / 2.5 + 7 * (steady - .62)
    sung = sigmoid(4 * (lean - .5))
    spoken = sigmoid(3 * np.log((speech + 1e-4) / .2)) * sigmoid(-4 * (lean + 1))
    return np.where(steady < 0, 0, sung), np.where(steady < 0, 0, spoken)


if __name__ == '__main__':
    folder, data = sys.argv[1:]
    rows = [json.loads(line) for line in open(f'{data}/rows.jsonl')]
    maybe = np.array([row['name'] in VOICES for row in rows])
    if os.path.exists(f'{data}/checked.npz'):
        # Voices whose names don't say so, as far as an earlier `train.py check` heard them.
        checked = np.load(f'{data}/checked.npz')
        maybe |= checked['fused'][:, [k in VOICES for k in checked['classes']]].sum(1) > .3
    paths = [row['path'] for row, voice in zip(rows, maybe) if voice]
    device = 'mps' if torch.backends.mps.is_available() else 'cuda' if torch.cuda.is_available() else 'cpu'
    model = ASTForAudioClassification.from_pretrained(MODEL).to(device).half().eval()
    label = [model.config.id2label[i] for i in range(model.config.num_labels)]
    chances, steady = [], []
    with torch.inference_mode():
        for inputs, held_share in DataLoader(Clips(folder, paths, ASTFeatureExtractor.from_pretrained(MODEL)), batch_size=32, num_workers=8):
            chances.append(torch.sigmoid(model(inputs.to(device).half()).logits.float()).cpu().numpy())
            steady.append(held_share.numpy())
    chances, steady = np.concatenate(chances), np.concatenate(steady)
    most = lambda names: chances[:, [label.index(name) for name in names]].max(1)
    sung, spoken = weigh(most(SPEECH), most(SONG), steady)
    np.savez_compressed(f'{data}/voices.npz', paths=paths, sung=sung, spoken=spoken)

    by_eye = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'voices.json')
    by_eye = json.load(open(by_eye)) if os.path.exists(by_eye) else {}
    at = {path: i for i, path in enumerate(paths)}
    for kind, chance, other in (('sung', sung, spoken), ('spoken', spoken, sung)):
        found = [at[path] for path, what in by_eye.items() if what == kind and path in at]
        if found: print(f'{kind}: {(chance[found] > .5).mean():.0%} found, {(other[found] > .5).mean():.0%} taken for the other, of {len(found)}')
    print(f'{len(paths)} voices: {(sung > .5).mean():.0%} sung, {(spoken > .5).mean():.0%} spoken')
