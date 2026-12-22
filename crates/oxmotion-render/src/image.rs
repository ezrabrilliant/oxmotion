use oxmotion_core::FrameBuffer;

/// Encodes a frame as a PNG file. Transparent areas stay transparent.
pub fn encode_png(frame: &FrameBuffer) -> Vec<u8> {
    let mut pixels = frame.pixels.clone();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = unpremultiply(*pixel);
    }
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&pixels))
        .expect("writing to memory can't fail, and the data fits the header");
    file
}

/// PNG stores colours that aren't multiplied by their alpha.
fn unpremultiply([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    if a == 0 {
        return [0; 4];
    }
    let [wide_a, half] = [u16::from(a), u16::from(a) / 2];
    let [r, g, b] = [r, g, b].map(|c| ((u16::from(c) * 255 + half) / wide_a).min(255) as u8);
    [r, g, b, a]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_divided_by_their_alpha() {
        assert_eq!(unpremultiply([128, 0, 64, 128]), [255, 0, 128, 128]);
        assert_eq!(unpremultiply([10, 20, 30, 255]), [10, 20, 30, 255]);
        assert_eq!(unpremultiply([0, 0, 0, 0]), [0; 4]);
    }

    #[test]
    fn the_file_decodes_to_the_same_image() {
        let mut frame = FrameBuffer::new(2, 1);
        frame.pixels = vec![255, 0, 0, 255, 0, 64, 0, 128];
        let file = encode_png(&frame);
        let mut reader = png::Decoder::new(std::io::Cursor::new(file))
            .read_info()
            .unwrap();
        let mut decoded = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut decoded).unwrap();
        assert_eq!((info.width, info.height), (2, 1));
        assert_eq!(decoded, [255, 0, 0, 255, 0, 128, 0, 128]);
    }
}
