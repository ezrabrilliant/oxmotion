use std::fmt;

/// What turns the frames into H.264.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoder {
    /// x264 on the processor. It works everywhere and gives the smallest files.
    #[default]
    X264,
    /// NVENC, a part of NVIDIA's graphics cards.
    Nvenc,
    /// Quick Sync, a part of Intel's processors and graphics cards.
    QuickSync,
}

impl fmt::Display for Encoder {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Encoder::X264 => "x264",
            Encoder::Nvenc => "NVENC",
            Encoder::QuickSync => "Quick Sync",
        })
    }
}

impl Encoder {
    /// Whether it is a chip, which a computer may not have.
    pub(crate) fn is_hardware(self) -> bool {
        self != Encoder::X264
    }

    /// Whether quality 0 gives back exactly the frames that it got.
    pub(crate) fn can_be_lossless(self) -> bool {
        self != Encoder::QuickSync
    }

    /// How the encoder takes colours: at full size for the brightness, and at half the width and
    /// height for the rest.
    pub(crate) fn pixel_format(self) -> &'static str {
        match self {
            Encoder::X264 | Encoder::Nvenc => "yuv420p",
            // The same in another order, and the only one that it takes.
            Encoder::QuickSync => "nv12",
        }
    }

    /// FFmpeg's options for this encoder with a quality from 0 to 51.
    pub(crate) fn options(self, crf: u8) -> Vec<String> {
        let options = match (self, crf) {
            (Encoder::X264, _) => format!("-c:v libx264 -preset medium -crf {crf}"),
            (Encoder::Nvenc, 0) => "-c:v h264_nvenc -preset p4 -tune lossless".to_string(),
            // With its variable bitrate (`-cq`), it holds back in difficult scenes and doesn't
            // say so. The preset p5 takes longer and gives the same quality and size.
            (Encoder::Nvenc, _) => {
                // On charts, text and noise, adding two gave the closest match to x264.
                let quantizer = crf.saturating_add(2).min(51);
                format!("-c:v h264_nvenc -preset p4 -rc constqp -qp {quantizer}")
            }
            // On Iris Xe, adding two as for NVENC loses too much detail at CRF 18 and 28.
            // Keep the same number and allow at most 250 frames between keyframes.
            (Encoder::QuickSync, _) => {
                format!("-c:v h264_qsv -preset medium -q:v {crf} -g 250")
            }
        };
        options.split(' ').map(str::to_string).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quality_becomes_what_each_encoder_calls_it() {
        for (encoder, crf, expected) in [
            (Encoder::X264, 0, "-c:v libx264 -preset medium -crf 0"),
            (Encoder::X264, 18, "-c:v libx264 -preset medium -crf 18"),
            (
                Encoder::Nvenc,
                0,
                "-c:v h264_nvenc -preset p4 -tune lossless",
            ),
            (
                Encoder::Nvenc,
                18,
                "-c:v h264_nvenc -preset p4 -rc constqp -qp 20",
            ),
            (
                Encoder::Nvenc,
                51,
                "-c:v h264_nvenc -preset p4 -rc constqp -qp 51",
            ),
            (
                Encoder::QuickSync,
                18,
                "-c:v h264_qsv -preset medium -q:v 18 -g 250",
            ),
            (
                Encoder::QuickSync,
                28,
                "-c:v h264_qsv -preset medium -q:v 28 -g 250",
            ),
        ] {
            assert_eq!(encoder.options(crf).join(" "), expected);
        }
    }
}
