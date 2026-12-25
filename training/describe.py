"""Describes every sample with the two big CLAP models (about 3 minutes each for 30,000 samples).

    python describe.py <samples> <data>

Reads <data>/rows.jsonl, which `lab export` writes, and writes <data>/described.npz. Only needed for
training: the app never runs these models.
"""
import json, os, sys, time
for name in ('OMP_NUM_THREADS', 'VECLIB_MAXIMUM_THREADS', 'OPENBLAS_NUM_THREADS'): os.environ[name] = '1'
import numpy as np, torch
from torch.utils.data import DataLoader, Dataset
from transformers import ClapModel, ClapProcessor

torch.set_num_threads(1)
MODELS = ['laion/larger_clap_general', 'laion/larger_clap_music_and_speech']


class Clips(Dataset):
    """The first ten seconds of each file, as the mel spectrogram CLAP takes."""
    def __init__(self, folder, paths, extractor): self.folder, self.paths, self.extractor = folder, paths, extractor
    def __len__(self): return len(self.paths)
    def __getitem__(self, i):
        import soundfile, soxr
        try:
            with soundfile.SoundFile(os.path.join(self.folder, self.paths[i])) as file:
                rate = file.samplerate
                audio = file.read(int(rate * 10), dtype='float32', always_2d=True).mean(1)
            if rate != 48000: audio = soxr.resample(audio, rate, 48000, quality='MQ')
            audio = audio / max(1e-6, np.abs(audio).max()) * .9
            if len(audio) < 480: audio = np.pad(audio, (0, 480 - len(audio)))
            readable = True
        except Exception:
            audio, readable = np.zeros(48000, 'float32'), False
        mel = self.extractor(audio[:480000], sampling_rate=48000, return_tensors='pt', truncation='rand_trunc', padding='repeatpad')
        return mel['input_features'][0], readable


if __name__ == '__main__':
    folder, data = sys.argv[1:]
    device = 'mps' if torch.backends.mps.is_available() else 'cuda' if torch.cuda.is_available() else 'cpu'
    kind = torch.float32 if device == 'cpu' else torch.float16
    paths = [json.loads(line)['path'] for line in open(f'{data}/rows.jsonl')]
    parts = []
    for name in MODELS:
        started = time.time()
        model = ClapModel.from_pretrained(name, dtype=kind).eval().to(device)
        clips = Clips(folder, paths, ClapProcessor.from_pretrained(name).feature_extractor)
        found, readable = [], []
        with torch.inference_mode():
            for mel, ok in DataLoader(clips, batch_size=32, num_workers=12, prefetch_factor=4):
                longer = torch.zeros(len(mel), 1, dtype=torch.bool, device=device)
                found.append(model.audio_model(input_features=mel.to(device, kind), is_longer=longer).pooler_output.float().cpu().numpy())
                readable.append(ok.numpy())
        parts.append(np.concatenate(found).astype('float16'))
        print(name, parts[-1].shape, f'{time.time() - started:.0f} s', flush=True)
    np.savez(f'{data}/described.npz', paths=np.array(paths), described=np.concatenate(parts, 1), readable=np.concatenate(readable))
