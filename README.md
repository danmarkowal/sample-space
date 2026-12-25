<div align="center">

<img src="assets/icon.png" width="144" alt="">

# Sample Space

**A map of your samples, arranged by how they sound.**<br>
Find similar and unusual sounds without searching through hundreds of folders. For macOS and Windows.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/light.png">
  <img src="docs/map.png" alt="Sample Space: a map with a coloured dot for each of 29,770 samples, grouped by sound, between a panel of filters and a list of hats picked with Nudge">
</picture>

</div>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/filter.png" alt="The map with only drums on it, and hats hidden"><br>
      <b>Filter by type, character, key and more.</b> Show all drums but no hats: the closest rule wins.
    </td>
    <td width="50%" valign="top">
      <img src="docs/axes.png" alt="The samples by brightness from left to right and by length from bottom to top"><br>
      <b>Choose the axes.</b> Arrange sounds by similarity, or by brightness, length, pitch, tempo and others.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/search.png" alt="A search for trap snare, with the snares it found lit up on the map"><br>
      <b>Search by genre.</b> <code>trap snare</code> also finds the ones in other packs that would fit.
    </td>
    <td width="50%" valign="top">
      <img src="docs/packs.png" alt="The list of packs, next to a map coloured by pack"><br>
      <b>Manage your packs.</b> Add them, take them out, or leave some out of the results for now.
    </td>
  </tr>
</table>

## Download and install (macOS)

1. Download [sample-space-macos.zip](https://github.com/danmarkowal/sample-space/releases/latest/download/sample-space-macos.zip), the latest build for Apple Silicon and Intel Macs. Earlier builds are on the [Releases page](https://github.com/danmarkowal/sample-space/releases).
2. Double-click the zip to unpack it, if your browser hasn't already, and move Sample Space to your Applications folder.
3. The app isn't notarised by Apple, so macOS blocks a downloaded copy. Allow it by running this in Terminal:

   ```sh
   xattr -dr com.apple.quarantine "/Applications/Sample Space.app"
   ```

Every change to the app on `master` is built by GitHub Actions and published as a new release.

## Build it yourself

You need [Rust](https://rustup.rs).

```sh
scripts/install-macos.sh   # macOS: builds the app and puts it in the Applications folder
cargo run --release        # anywhere
```

Add the folders your samples are in. They're only ever read. The library lives in
`~/Library/Application Support/danmarkowal/sample-space` (`%APPDATA%\danmarkowal\sample-space` on
Windows); set `SAMPLE_SPACE_FOLDER` to keep it somewhere else.

## Use it

- **Listen**: click a dot, or hold the button and sweep. Click the current one to hear it again.
- **Move around**: scroll with two fingers, pinch or use the wheel to zoom, Option-drag to pan.
- **Side panels**: drag their inner edges to make them wider or narrower, or all the way to close them.
  The buttons at either end of the top bar hide and show them. The map stays the size
  it is, and a larger window shows more of it. Press 0 to fit it to the window.
- **Axes and colour**: pick what decides them at the top.
- **Density**: the slider on the map sets how close together the dots are. Filtering gives what's left
  more room.
- **Search**: type part of a name, or pick a pack or folder from the list under the search field.
  Genres work too: `trap snare` finds the snares in trap packs, and the ones in other packs that would
  fit. `-trap` leaves them out.
- **Packs**: the Packs tab on the left lists them all. Untick a pack (or a whole folder of them) to
  exclude its samples from the map and every result, whatever the filters say. The cross
  takes it out of the library, and "Removed" at the bottom of the list brings it back. Click a name to
  see only that pack. Add packs with the button below the list, or drop folders on the panel.
- **Changes in your folders**: new, changed, renamed and deleted samples show up by themselves after a
  second or two. What you did with a sample stays with it when it or its folder is renamed or moved.
  Some network drives don't tell about changes; the round arrow next to "Add packs…" does it by hand.
- **Filter**: click a type to show only that; click its eye, right-click or Option-click to hide it. The closest rule wins, so "show Drums, hide Hat" does what it says.
- **Nudge**: steps to a similar sound in a random direction, and lists where you've been. Stride sets
  how far it goes.
- **Take samples along**: drag the current dot, its waveform, or rows of the list into your DAW.
- **Fix a type**: click the icon next to the sample's name.

| Key | |
|---|---|
| N | Nudge |
| Enter | Add the current sample to the walk |
| Up, Down | Move through the list; with Shift, select several |
| Delete | Take off the list; hold it to go on through the walk |
| Cmd+Z | Go back to the sound before, or undo a change to the walk; Ctrl+Z works too. Press again to go further back |
| L | Switch between the walk and favourites |
| Left, Right | Step through similar samples |
| Option+arrows | Go to the next dot that way |
| R | Jump to something unusual you haven't played much |
| Space | Play or stop |
| F, T | Favourite, change the type |
| X, Y, C | Choose the axes and the colours |
| 0, +, − | Fit, zoom in, zoom out |
| [, ] | Show or hide the left and the right panel |
| Cmd+F, Cmd+A, Cmd+C | Search, select the list, copy files |
| ? | Show all of these |

On Windows, Cmd is Ctrl and Option is Alt.

## How it works

Each file is decoded once and measured: spectrum, pitch, key, tempo, onsets, and more
(`src/analysis`). A small neural network bundled with the app (`assets/model.bin`) names the type and
gives 48 numbers that are close for sounds that are alike. File and folder names are evidence too, but
don't decide on their own: when the sound clearly says something else, the sound wins
(`src/classify/model.rs`). Voices are split into sung and spoken; one that's clearly neither, like a
shout or a chopped-up word, stays a plain vocal. Similarity search is exact, over an index of cells (`src/index/vectors.rs`); the map is
a UMAP-style layout of the same numbers (`src/index/layout.rs`). Results are kept in one database, so
only new and changed files are analysed again. The system says when something
changed in the folders (`src/library/watch.rs`), and then they're compared with the database.

## Develop

```sh
cargo test --release
# Screenshots without a window; the library is kept in PREVIEW_DIR
PREVIEW_DIR=/some/dir PREVIEW_SAMPLES=/some/samples cargo test --release --lib render_previews -- --ignored
# The ones at the top of this page, which docs/ has as PNG. They show the names of packs and samples.
PREVIEW_DIR=/some/dir PREVIEW_SAMPLES=/some/samples cargo test --release --lib render_readme -- --ignored
```

### How accurate it is

By sound alone, without looking at names, on sounds from people whose sounds it never learned from.
The model before this one had only learned from one person's packs.

| Tested on | Exact type, before | now | Group (drums, vocal, ...), before | now |
|---|---|---|---|---|
| Hip-hop one-shots, 4,495 | 62% | 79% | 92% | 96% |
| SwapHits one-shots, 1,531 | 62% | 74% | 82% | 88% |
| FSD50K, labelled by listeners, 1,791 | 53% | 74% | 73% | 85% |
| Freesound, by titles, new uploaders | 53% | 57% | 69% | 75% |
| NSynth notes, 4,096 | 33% | 49% | 60% | 70% |
| VocalSet singing, 900 | 59% | 64% | 73% | 75% |
| LibriSpeech speech, 891 | 95% | 97% | 97% | 99% |

FSD50K also comes from Freesound, like some of the training sounds, but from other uploaders, and SwapHits
has the same makers as one of the training sets. In sample
packs it has never heard, the type is right for 84% of 318 files labelled by hand from the sound alone, and
for 97% together with the names. Weak spots: snares and claps that sound like hats or percussion,
bass notes that sound like keys, and choirs.

- **Key**: shown when it's likely to mean something. For loops from other Freesound uploaders that's half of
  them, and 58% of those keys are exactly right, 69% counting relative keys. In excerpts of finished
  dance tracks it's a quarter, with half of the keys right.
- **Tempo**: right for 70% of 1,055 loops from other Freesound uploaders, and 74% of those timed by experts. Most of the rest are half or double:
  very slow ones (below 80 BPM) are usually given as double.

A key or tempo in the file name always wins over what was measured.

### Retrain the classifier

It learns from folders whose names say what's in them, with the help of CLAP, a big audio model that
only runs during training. A second one, taught on AudioSet, and how steadily the pitch is held tell sung
from spoken voices. This needs Python with torch, transformers, soundfile and soxr.

For each collection of samples:

```sh
cargo run --release --example lab analyze <samples> <cache>
cargo run --release --example lab export <samples> <cache> <data>
cargo run --release --example lab vary <samples> <cache> <data> 3   # altered copies
python training/describe.py <samples> <data>
python training/voices.py <samples> <data>
```

Then, with your own packs and the open datasets ([training/open](training/open/README.md)):

```sh
python training/train.py check <data>...                 # scores it on packs it has never heard
python training/train.py train <network.json> <data>...
python training/open/compare.py <network.json>           # scores it on the open test sets
cargo run --release --example lab bundle <samples> <cache> <network.json> assets/model.bin
```

After changing what's measured, raise `ANALYSIS_VERSION` and retrain.
