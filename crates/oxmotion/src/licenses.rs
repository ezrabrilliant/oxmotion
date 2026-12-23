use std::io::Write;

/// Prints the licences that have to come with the program.
pub fn run() {
    // A reader that stops early, as `head` does, isn't an error.
    let _ = write!(
        std::io::stdout(),
        "\
oxmotion {version} is licensed under MIT or Apache-2.0, at your choice:
{repository}

It contains the font Inter, which has this licence:

{inter}",
        version = env!("CARGO_PKG_VERSION"),
        repository = env!("CARGO_PKG_REPOSITORY"),
        inter = oxmotion_render::INTER_LICENSE,
    );
}
