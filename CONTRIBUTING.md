# Contributing

Bug reports, ideas and pull requests are welcome. For a larger change, please open an issue first, so that we can agree on how it should work. For a bug, a small project that shows it helps most, with the output of `ffmpeg -version` if video or sound is involved.

## Build it

You need the same things as for [installing it](README.md#try-it): Rust, a C compiler, FFmpeg 6 or newer, and on Linux the headers of ALSA. `rust-toolchain.toml` names the version of Rust, which rustup installs by itself.

To try a change with the example videos, run this in the folder `examples`:

```sh
cargo run --release -p oxmotion -- preview
```

Without `--release`, drawing is many times slower.

## Test it

```sh
cargo fmt --all
cargo clippy --workspace --all-targets
cargo test --workspace                          # without FFmpeg
cargo test --workspace -- --include-ignored     # everything
```

CI runs the tests on Linux, Windows and macOS, those that need FFmpeg only on Linux and Windows. It checks the format and clippy on Linux, where each warning is an error.

Some changes need another command:

| You changed | Run |
|---|---|
| How something looks | `cargo xtask bless`, which accepts the new pictures. Look at each one before you commit it |
| The drawing on the GPU | `cargo xtask test-gpu`. With `OXMOTION_GPU=software`, it needs no graphics card |
| What TSX files can import, or a style | `cargo xtask types`, which needs Node.js |
| `docs/reference.md` | `cp docs/reference.md plugin/skills/make-video/`. The skills for coding agents have their own copy |
| Something that costs time | `cargo xtask bench`, [see there](bench/README.md) |

The scenes in `tests/scenes/` are drawn and compared with `tests/snapshots/`, pixel by pixel. A new style or element gets a scene, and a place in [the reference](docs/reference.md): a test fails if the reference leaves something out, or if one of its examples doesn't work. The same test checks the examples in the skills.

## Where things are

```
crates/
  oxmotion           the program: new, preview, render, still
  oxmotion-preview   the preview window
  oxmotion-render    puts the rest together: loads a project, draws its frames, makes the video
  oxmotion-js        compiles TSX with oxc and runs it in QuickJS. js/ is what "oxmotion" exports
  oxmotion-scene     styles, layout and text: from elements to a list of things to draw
  oxmotion-raster    draws that list, on the CPU or the GPU
  oxmotion-media     reads images, SVG files, videos and sounds
  oxmotion-encode    writes the MP4
  oxmotion-ffmpeg    finds FFmpeg and runs it
  oxmotion-core      the types that they share
examples/            the example videos
plugin/              the skills for coding agents, and .claude-plugin/ lists them for Claude Code
tests/               scenes, their pictures, and the files that they use
bench/               the benchmark
xtask/               the commands that start with `cargo xtask`
```

[The design](docs/superpowers/specs/2026-12-10-oxmotion-design.md) says why it is built like this.

Three rules matter more than the others:

- **The same project gives the same frames,** whatever the number of threads, and whichever frames were drawn before.
- **Nothing is left out silently.** What oxmotion can't draw gives a warning or an error, with the line in the user's code.
- **No code from Remotion,** also not translated. Its licence isn't an open-source one. What its documentation says about how a function behaves is fine to follow.

## Make a release

1. In `Cargo.toml`, change `version` in `[workspace.package]`, and in the line of each `oxmotion-…` crate. `cargo check` then updates `Cargo.lock`.
2. Run all of the tests above, and `cargo xtask test-gpu` on a computer with a graphics card, because CI has none.
3. `cargo package --workspace --locked` builds every crate the way crates.io will get it. CI does this too. If you run it twice for one version, delete `oxmotion*` in `~/.cargo/registry/src/*/` and the folder `target` before the second time: cargo would use the crates of the first time again.
4. Check that the status and the install command in `README.md` are still right.
5. Merge into `main`, and wait for CI.
6. `cargo publish --workspace --locked`. A version can't be changed or deleted afterwards.
7. Tag the commit as `v` and the version, and write the release notes on GitHub.

The first version is an exception: crates.io takes 5 new crates at once, and then one every 10 minutes. So it is published in this order, with 10 minutes before each command but the first:

```sh
cargo publish --locked -p oxmotion-core -p oxmotion-ffmpeg -p oxmotion-encode -p oxmotion-js -p oxmotion-raster
cargo publish --locked -p oxmotion-media
cargo publish --locked -p oxmotion-scene
cargo publish --locked -p oxmotion-render
cargo publish --locked -p oxmotion-preview
cargo publish --locked -p oxmotion
```
