//! 把截图（RGBA 非预乘）编码成 PNG。报告图片底色不透明，所以存成 RGB（体积小四分之一）。

use std::fs::File;
use std::io::{self, BufWriter};
use std::path::Path;

/// 2 倍图标成 144 DPI（每米 5669 像素），打印 / 插入文档时是界面上的逻辑尺寸。
const PIXELS_PER_METER: u32 = 5669;

pub fn write_rgb(path: &Path, width: u32, height: u32, rgba: &[u8]) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let mut enc = png::Encoder::new(file, width, height);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Balanced);
    enc.set_pixel_dims(Some(png::PixelDimensions {
        xppu: PIXELS_PER_METER,
        yppu: PIXELS_PER_METER,
        unit: png::Unit::Meter,
    }));
    let mut writer = enc.write_header().map_err(io::Error::other)?;
    writer
        .write_image_data(&rgb(rgba))
        .map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}

fn rgb(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|p| [p[0], p[1], p[2]])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_alpha() {
        assert_eq!(rgb(&[1, 2, 3, 255, 4, 5, 6, 0]), vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn writes_a_decodable_png() {
        let dir = std::env::temp_dir().join(format!("echo-report-png-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.png");
        write_rgb(&path, 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");
        let dec = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = dec.read_info().unwrap();
        let mut buf = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        assert_eq!(&buf[..6], &[255, 0, 0, 0, 0, 255]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
