//! Album art: OS thumbnail bytes -> 120x120 RGB565 -> protocol frames.

use geist_protocol::{
    crc32_update, encode_vec, ArtFormat, HostToDevice, ART_CHUNK_LEN, ART_SIZE,
};
use image::imageops::FilterType;

/// Convert an encoded image (PNG/JPEG/BMP) to big-endian RGB565 pixels.
pub fn to_rgb565(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let side = ART_SIZE as u32;
    let rgb = img.resize_to_fill(side, side, FilterType::Triangle).to_rgb8();
    let mut out = Vec::with_capacity((side * side * 2) as usize);
    for p in rgb.pixels() {
        let [r, g, b] = p.0;
        let v: u16 = ((r as u16 & 0xF8) << 8) | ((g as u16 & 0xFC) << 3) | (b as u16 >> 3);
        out.extend_from_slice(&v.to_be_bytes());
    }
    Some(out)
}

/// Build the ArtBegin / ArtChunk... / ArtEnd frame sequence.
pub fn frames(pixels: &[u8]) -> Vec<Vec<u8>> {
    let mut v = Vec::with_capacity(pixels.len() / ART_CHUNK_LEN + 2);
    v.push(
        encode_vec(&HostToDevice::ArtBegin {
            width: ART_SIZE,
            height: ART_SIZE,
            format: ArtFormat::Rgb565Be,
            total_len: pixels.len() as u32,
        })
        .unwrap(),
    );
    for (i, chunk) in pixels.chunks(ART_CHUNK_LEN).enumerate() {
        let offset = (i * ART_CHUNK_LEN) as u32;
        v.push(encode_vec(&HostToDevice::ArtChunk { offset, data: chunk }).unwrap());
    }
    v.push(encode_vec(&HostToDevice::ArtEnd { crc: crc32_update(0, pixels) }).unwrap());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use geist_protocol::{decode, HostToDevice};

    #[test]
    fn png_to_frames() {
        // 300x200 solid red PNG, encoded in memory.
        let img = image::RgbImage::from_pixel(300, 200, image::Rgb([255, 0, 0]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();

        let px = to_rgb565(&png).unwrap();
        assert_eq!(px.len(), 120 * 120 * 2);
        assert_eq!(&px[..2], &[0xF8, 0x00], "pure red in RGB565 BE");

        let mut frames = frames(&px);
        assert_eq!(frames.len(), 1 + chunk_count(px.len()) + 1);
        let mut total = 0;
        for f in frames.iter_mut() {
            assert!(f.len() <= geist_protocol::MAX_FRAME_LEN);
            if let Ok(HostToDevice::ArtChunk { data, .. }) = decode::<HostToDevice>(f) {
                total += data.len();
            }
        }
        assert_eq!(total, px.len());
    }

    #[allow(non_snake_case)]
    fn chunk_count(n: usize) -> usize {
        n.div_ceil(ART_CHUNK_LEN)
    }
}
