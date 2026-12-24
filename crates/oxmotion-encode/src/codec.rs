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
        let quantizer = quantizer(crf);
        let options = match (self, crf) {
            (Encoder::X264, _) => format!("-c:v libx264 -preset medium -crf {crf}"),
            (Encoder::Nvenc, 0) => "-c:v h264_nvenc -preset p4 -tune lossless".to_string(),
            // With its variable bitrate (`-cq`), it holds back in difficult scenes and doesn't
            // say so. The preset p5 takes longer and gives the same quality and size.
            (Encoder::Nvenc, _) => {
                format!("-c:v h264_nvenc -preset p4 -rc constqp -qp {quantizer}")
            }
            // `-q:v` is a constant quantizer here too, and FFmpeg gets those of the different
            // kinds of frames from it as it does for NVENC. As in the others, a frame that
            // doesn't need an earlier one comes at least every 250 frames, for jumping to it.
            (Encoder::QuickSync, _) => {
                format!("-c:v h264_qsv -preset medium -q:v {quantizer} -g 250")
            }
        };
        options.split(' ').map(str::to_string).collect()
    }
}

/// The quantizer of H.264 that gives about the same quality as x264's CRF. x264 saves where
/// movement hides it, and a constant quantizer doesn't, so it can be a little higher. Measured
/// with NVENC on charts, text and noise: SSIM and size are closest with 2 more, for 10, 18 and 28.
fn quantizer(crf: u8) -> u8 {
    (crf + 2).min(51)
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
                "-c:v h264_qsv -preset medium -q:v 20 -g 250",
            ),
        ] {
            assert_eq!(encoder.options(crf).join(" "), expected);
        }
    }
}
