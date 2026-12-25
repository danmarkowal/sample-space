# Open datasets

What the bundled network, the key profiles and the tempo weights learned from besides sample packs, and
what they're tested on. No audio is kept in this repository.

## Learned from

| Dataset | Used for | Licence |
|---|---|---|
| [FSD50K](https://huggingface.co/datasets/philgzl/fsd50k), development part, 7,655 sounds | Types; labels checked by listeners | CC0 and CC BY sounds only |
| [Freesound](https://huggingface.co/datasets/benjamin-paine/freesound-laion-640k), 8,624 sounds | Types, key, tempo; from titles and tags | CC0 and CC BY sounds only |
| [SwapKits](https://zenodo.org/records/3994999), 5,600 sounds | Types; from folder and file names | CC BY 4.0 |
| [MusicBench](https://huggingface.co/datasets/amaai-lab/MusicBench), 865 clips | Key profiles; its keys were estimated by software, so only the sure ones | CC BY-SA 3.0 |
| [GiantSteps and MTG keys](https://huggingface.co/datasets/ltuncay/chime-giantsteps-key), 138 excerpts of the training part | Key profiles | Research datasets; see their page |
| [WaivOps](https://zenodo.org/records/10278066) drum loops ([pop rock](https://zenodo.org/records/14038284), [trap](https://zenodo.org/records/15734094), [lo-fi](https://zenodo.org/records/15493892)), 278 loops | Tempo weights; loops without a key | CC BY 4.0 |

[credits.csv](credits.csv) lists every Freesound and FSD50K sound the network learned from, with its uploader
and licence. The sound is at `https://freesound.org/s/<freesound_id>`.

Non-commercial and Sampling+ sounds are left out of what the network learns from (`pick.py`, `collect.py`).

## Only tested on

FSD50K's evaluation part, Freesound sounds of other uploaders, SwapHits (from the same record as SwapKits),
[hip-hop one-shots](https://huggingface.co/datasets/yojul/one-shot-hip-hop-drums),
[NSynth](https://huggingface.co/datasets/jg583/NSynth),
[VocalSet](https://huggingface.co/datasets/Bill13579/vocalset-mirror),
[LibriSpeech](https://huggingface.co/datasets/openslr/librispeech_asr), the test part of GiantSteps, and the
[Freesound Loop Dataset](https://zenodo.org/records/3967852), whose keys and tempos were set by experts.
The network's size and the mix of collections were chosen with a quarter of the sample packs held out;
these sets were looked at along the way too, so expect a little less on something entirely new.

## Steps

Run everything from an empty work folder with about 60 GB of room; `P` is this folder and `LAB` the
compiled `lab` example. Downloads go in `dl/`, sounds in `lib/<set>`, what's known about them in `truth/`,
exports of `lab` in `data/<set>`, and finished collections in `sets/`.

1. Download with `fetch.py <url> <out>`. For Freesound: `meta.py dl/freesound.jsonl` reads all titles,
   `pick.py LAB` and `pick2.py` choose, `pull.py dl/picks.json <seconds>` gets the chosen sounds.
2. Unpack: `build.py hiphop|nsynth|voices|fsdeval|fsddev`, `build_kits.py LAB`, `build_freesound.py`,
   `build_musicbench.py`, `build_giantsteps.py`.
3. For every set, the steps in the main README from `lab analyze` to `voices.py`. The test sets only need
   `analyze` and `export`. The sample packs are the set `own`.
4. `collect.py <set>...` makes the collections for `train.py`, `leaks.py` finds test sounds that share an
   uploader or audio with them, and `compare.py <network.json>...`, `score.py` and `similar.py` test.
5. Key: `keymix.py`, then `gatefit.py`. Tempo: `tempodata.py <packs>`, `lab tempos / dl/tempo.txt
   dl/tempo.f32`, then `tempofit.py`. Their results go into `src/analysis/key.rs` and `tempo.rs` by hand.

The sounds behind the present network came in two downloads and this does it in one, so a new run won't
give exactly the same choice of Freesound sounds.
