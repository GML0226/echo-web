//! 应用图标 PNG 解码。
//!
//! daemon 存进 `app.icon` 的是它自己编码的 32px RGBA PNG（zlib「stored」不压缩块，见
//! `echo-daemon/src/png.rs`），先走这里的最小解码器：8 位 RGBA / RGB、非隔行、stored 块、5 种行过滤。
//! 其他 PNG（例如演示数据脚本用 System.Drawing 提取的压缩图标）交给报告导出已经在用的 `png` crate。
//! 都解不了时返回 `None`，界面显示首字母占位。

/// 图标最大边长，防止异常数据占用大量内存。
const MAX_SIDE: u32 = 256;
const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// 解码成 `(宽, 高, RGBA 非预乘像素)`。
pub fn decode_rgba(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    decode_stored(png).or_else(|| decode_any(png))
}

/// 用 `png` crate 解任意 PNG（调色板、灰度、16 位都展开成 8 位 RGBA）。
fn decode_any(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(
        png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
    );
    let mut reader = dec.read_info().ok()?;
    let (w, h) = {
        let info = reader.info();
        (info.width, info.height)
    };
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let out = reader.next_frame(&mut buf).ok()?;
    buf.truncate(out.buffer_size());
    let rgba = match out.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        _ => return None,
    };
    (rgba.len() == (w * h * 4) as usize).then_some((w, h, rgba))
}

fn decode_stored(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if png.len() < 8 || png[..8] != SIGNATURE {
        return None;
    }
    let mut pos = 8;
    let mut header: Option<(u32, u32, u8)> = None;
    let mut idat = Vec::new();
    while pos + 8 <= png.len() {
        let len = u32::from_be_bytes(png[pos..pos + 4].try_into().ok()?) as usize;
        let ty = &png[pos + 4..pos + 8];
        let data = png.get(pos + 8..pos + 8 + len)?;
        match ty {
            b"IHDR" if data.len() == 13 => {
                let w = u32::from_be_bytes(data[0..4].try_into().ok()?);
                let h = u32::from_be_bytes(data[4..8].try_into().ok()?);
                let (depth, color, interlace) = (data[8], data[9], data[12]);
                if depth != 8 || !(color == 6 || color == 2) || interlace != 0 {
                    return None;
                }
                if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
                    return None;
                }
                header = Some((w, h, color));
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len; // 长度 + 类型 + 数据 + CRC
    }
    let (w, h, color) = header?;
    let channels = if color == 6 { 4 } else { 3 };
    let stride = w as usize * channels;
    let raw = inflate_stored(&idat)?;
    if raw.len() < (stride + 1) * h as usize {
        return None;
    }
    let pixels = unfilter(&raw, stride, h as usize, channels)?;
    let rgba = if channels == 4 {
        pixels
    } else {
        pixels
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect()
    };
    Some((w, h, rgba))
}

/// zlib 流里只有 stored 块时解出原始数据；遇到压缩块返回 `None`。
fn inflate_stored(z: &[u8]) -> Option<Vec<u8>> {
    let (cmf, flg) = (*z.first()?, *z.get(1)?);
    if cmf & 0x0F != 8 || (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 || flg & 0x20 != 0 {
        return None;
    }
    let mut pos = 2;
    let mut out = Vec::new();
    loop {
        let head = *z.get(pos)?;
        if (head >> 1) & 0b11 != 0 {
            return None; // 压缩块：不支持
        }
        // stored 块：块头之后按字节对齐，接 LEN / NLEN
        let len = u16::from_le_bytes([*z.get(pos + 1)?, *z.get(pos + 2)?]);
        let nlen = u16::from_le_bytes([*z.get(pos + 3)?, *z.get(pos + 4)?]);
        if len != !nlen {
            return None;
        }
        let start = pos + 5;
        out.extend_from_slice(z.get(start..start + len as usize)?);
        pos = start + len as usize;
        if head & 1 == 1 {
            return Some(out);
        }
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = (
        (p - i16::from(a)).abs(),
        (p - i16::from(b)).abs(),
        (p - i16::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// 去掉每行开头的过滤类型字节并还原像素。
fn unfilter(raw: &[u8], stride: usize, rows: usize, bpp: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; stride * rows];
    for y in 0..rows {
        let line = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let (filter, src) = (line[0], &line[1..]);
        let (done, rest) = out.split_at_mut(y * stride);
        let prev = if y > 0 {
            &done[(y - 1) * stride..]
        } else {
            &[][..]
        };
        let cur = &mut rest[..stride];
        for x in 0..stride {
            let a = if x >= bpp { cur[x - bpp] } else { 0 };
            let b = prev.get(x).copied().unwrap_or(0);
            let c = if x >= bpp {
                prev.get(x - bpp).copied().unwrap_or(0)
            } else {
                0
            };
            let pred = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return None,
            };
            cur[x] = src[x].wrapping_add(pred);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 和 daemon 一样的编码方式（stored 块，CRC 写 0：解码器不校验 CRC）。
    fn encode(w: u32, h: u32, filtered_rows: &[u8]) -> Vec<u8> {
        let mut z = vec![0x78, 0x01, 1];
        let len = filtered_rows.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(filtered_rows);
        z.extend_from_slice(&[0, 0, 0, 0]); // adler32（不校验）
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut out = SIGNATURE.to_vec();
        for (ty, data) in [(b"IHDR", &ihdr), (b"IDAT", &z), (b"IEND", &Vec::new())] {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(ty);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0, 0, 0, 0]);
        }
        out
    }

    #[test]
    fn decodes_unfiltered_rgba() {
        let rows = [0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 9, 10, 11, 12, 13, 14, 15, 16];
        let (w, h, px) = decode_rgba(&encode(2, 2, &rows)).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(px, (1..=16).collect::<Vec<u8>>());
    }

    #[test]
    fn decodes_sub_and_up_filters() {
        // 第一行 Sub：第二个像素 = 前一像素 + 差值；第二行 Up：= 上一行 + 差值
        let rows = [1, 10, 20, 30, 40, 1, 1, 1, 1, 2, 5, 5, 5, 5, 0, 0, 0, 0];
        let (_, _, px) = decode_rgba(&encode(2, 2, &rows)).unwrap();
        assert_eq!(
            px,
            vec![
                10, 20, 30, 40, 11, 21, 31, 41, 15, 25, 35, 45, 11, 21, 31, 41
            ]
        );
    }

    #[test]
    fn rejects_garbage_and_compressed() {
        assert!(decode_rgba(b"not a png").is_none());
        let mut png = encode(1, 1, &[0, 1, 2, 3, 4]);
        // 把块类型改成「固定 Huffman」
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
        png[idat + 4 + 2] = 0b011;
        assert!(decode_rgba(&png).is_none());
    }
}
