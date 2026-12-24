# Benchmark

How long does oxmotion take to export a video, compared with [Remotion](https://www.remotion.dev)? The results are in [results/](results/).

## Run it

```sh
cargo xtask bench --name my-machine
```

It needs Rust, FFmpeg 6 or later on your `PATH`, Node.js with npm, a GPU, and about 20 minutes. The first run downloads Remotion and the browser it renders with (Chrome Headless Shell). Close other programs first, and don't run it in a folder that a cloud service synchronises: uploading Remotion's packages would slow everything down. `--runs 1` is a quick try.

The results are written to `results/<date>-<name>`: a page (`.md`), the time of every export (`.json`), and pictures of both videos side by side (`.jpg`). They contain the model of your processor and GPU, the amount of memory, the system and the versions, and nothing else about you.

Remotion isn't open source under an OSI licence, and companies above a certain size have to pay for it. Read [its licence](https://github.com/remotion-dev/remotion/blob/main/LICENSE.md) before you run this. This repo contains only our own scenes for it, not its code.

## Measure JavaScript frame preparation

The [test](../crates/oxmotion-js/tests/prepare.rs) times a diagram with 800 paths. One project builds its elements once and reuses them. The other rebuilds the diagram every frame and moves each path.

~~~sh
cargo test --release --locked -p oxmotion-js --test prepare -- --ignored --nocapture
~~~

Each result averages 100 frames in a fresh JavaScript engine. The timer includes running the component and turning its output into Rust nodes. It excludes loading the project, layout, drawing and encoding. To compare revisions, use the same test file on each and run the builds in alternating order.

## Measure frame decoding

To time how long Rust takes to read the JSON for a diagram with 800 paths, run this from the repository root.

```sh
cargo test --release -p oxmotion-core --test decode -- --ignored --nocapture
```

The [test](../crates/oxmotion-core/tests/decode.rs) decodes the same frame 400 times and reports the mean in milliseconds per frame. It excludes JavaScript, layout, drawing and encoding. To compare two revisions, use the same test file in both, alternate the order of runs and compare the results with a full export.

## Measure loading a JSON import

To time a single worker loading a project with 80,000 JSON records, run this from the repository root.

```sh
cargo test --release -p oxmotion-js --test load_json -- --ignored --nocapture
```

The [test](../crates/oxmotion-js/tests/load_json.rs) reports the mean of five loads into fresh JavaScript engines. This includes reading, checking and parsing the data. It excludes creating the fixture, rendering frames and encoding video.

## Measure drawing frosted glass

These [tests](../crates/oxmotion-raster/tests/glass.rs) draw two scenes at 1920 by 1080. The first places 12 frosted panels over 800 curved strokes. The second blurs the whole frame with a 4 px blur over alternating stripes. Each uses a single CPU worker and excludes JavaScript, layout and video encoding.

~~~sh
cargo test --release --locked -p oxmotion-raster --test glass -- --ignored --nocapture --test-threads=1
~~~

Each run reports the mean time per frame over 30 frames. For a comparison, use the same test file in both revisions and alternate the order of runs. A full export with a single panel or fewer paths may see a much smaller change.

## The scenes

Each scene is written twice with the same numbers, in [oxmotion/src](oxmotion/src) and [remotion/src](remotion/src): 300 frames of 1920×1080 at 30 fps.

| Scene | What is in it | What it tests |
|---|---|---|
| `simple-spring` | A title card: two lines of text, a gradient and a bar | Little to draw, so encoding takes most of the time |
| `layer-heavy` | 200 turning boxes with shadows, transparency, blend modes and blurs | Drawing |
| `kinetic-text` | Four sentences whose words spring in one after the other | Text and animation code |

They show what these three videos cost. Your own video may behave differently, above all if it uses images, other videos or sound, which none of these three has.

## What is measured

- **Export:** from the start of the command to the finished MP4.
- **Drawing alone:** oxmotion without the encoder.
- **x264 alone:** the encoder with frames that are ready in memory. No export with these settings can be faster than this.
- **Frame 165 as a PNG:** from the start of the command to the finished picture. Everything in the scenes is visible there.
- **Most memory used:** all processes of the command together, measured in a run of its own. On Windows this is the memory that they share with nobody. On Linux and macOS, memory that several processes share is counted for each of them, so Remotion's number is too high there. Memory on the graphics card isn't included.

These times are the median of 5 runs, after one run that doesn't count. For the exports, the tools take turns, so that a slow minute of the machine affects all of them. The memory and Remotion's bundling are only measured once.

## How it stays fair

Where the tools differ, Remotion gets the better deal:

- **Remotion's settings are chosen for the machine.** The benchmark first tries three values of `--concurrency` (a quarter and half of the processor's threads, and all but one), each with two values of `--gl` (its default and `angle`), and then uses the fastest of these six for that scene. Every setting is tried once. oxmotion runs with its defaults.
- **Bundling isn't counted.** Remotion bundles a project before it renders. That happens once, outside of the measured times, and is reported separately. oxmotion's times include everything it does.
- **Both encode the same way:** x264 with CRF 18, the preset `medium`, `yuv420p` and BT.709. Each tool uses its own FFmpeg: Remotion comes with one, and oxmotion uses yours. The versions are in the results.
- **Remotion keeps its default for frames,** JPEG, which is faster than PNG.
- **The pictures show that the videos match.** The text looks slightly different up close, because Chrome and oxmotion smooth edges in their own way.

If you find something unfair, please open an issue.
