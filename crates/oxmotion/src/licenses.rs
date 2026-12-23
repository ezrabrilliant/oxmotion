use std::io::Write;

/// Prints the licences that have to come with the program.
pub fn run() {
    // A reader that stops early, as `head` does, isn't an error.
    let _ = write!(
        std::io::stdout(),
        "\
oxmotion {version} is licensed under MIT or Apache-2.0, at your choice:
{repository}

It contains two fonts, and code that follows other projects.

Inter, for videos and for the window of the preview:

{inter}

Hack, for code in the window of the preview:

{hack}

{code}",
        version = env!("CARGO_PKG_VERSION"),
        repository = env!("CARGO_PKG_REPOSITORY"),
        inter = oxmotion_render::INTER_LICENSE.trim_end(),
        hack = oxmotion_preview::HACK_LICENSE.trim_end(),
        code = oxmotion_render::THIRD_PARTY_LICENSES,
    );
}
