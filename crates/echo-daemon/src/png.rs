//! 最小 PNG 编码器（RGBA8，zlib「stored」不压缩块），只用于 32px 应用图标。
//!
//! 32×32×4 ≈ 4 KB 一张，不值得为压缩引入依赖。

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const MAX_STORED_BLOCK: usize = 65_535;

/// 把 `w × h` 的 RGBA（非预乘）像素编码成 PNG。`rgba.len()` 必须等于 `w * h * 4`。
pub fn encode_rgba(w: u32, h: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    let stride = w as usize * 4;
    if w == 0 || h == 0 || rgba.len() != stride * h as usize {
        return None;
    }

    // 每行前面加一个过滤类型字节 0（None）
    let mut raw = Vec::with_capacity((stride + 1) * h as usize);
    for row in rgba.chunks_exact(stride) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    // zlib：CMF=0x78（deflate, 32K 窗口），FLG=0x01（满足 (CMF*256+FLG) % 31 == 0）
    let blocks = raw.len().div_ceil(MAX_STORED_BLOCK);
    let mut z = Vec::with_capacity(raw.len() + blocks * 5 + 6);
    z.extend_from_slice(&[0x78, 0x01]);
    for (i, block) in raw.chunks(MAX_STORED_BLOCK).enumerate() {
        let last = i + 1 == blocks;
        let len = block.len() as u16;
        z.push(last as u8); // BFINAL + BTYPE=00
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = 8; // 位深
    ihdr[9] = 6; // RGBA
    // 压缩 / 过滤 / 隔行 都是 0

    let mut out = Vec::with_capacity(SIGNATURE.len() + z.len() + 3 * 12 + ihdr.len());
    out.extend_from_slice(&SIGNATURE);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    Some(out)
}

fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(ty);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// CRC-32（IEEE 802.3，反射多项式 0xEDB88320），逐位计算，数据量很小不需要查表。
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

pub fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_match_reference_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(adler32(b""), 1);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        // 长数据（跨过 5552 的分段）
        let big = vec![0xFFu8; 100_000];
        let (mut a, mut b) = (1u64, 0u64);
        for &x in &big {
            a = (a + x as u64) % 65_521;
            b = (b + a) % 65_521;
        }
        assert_eq!(adler32(&big), ((b << 16) | a) as u32);
    }

    #[test]
    fn one_pixel_png_layout() {
        let png = encode_rgba(1, 1, &[255, 0, 0, 128]).unwrap();
        assert_eq!(&png[..8], &SIGNATURE);
        // IHDR
        assert_eq!(&png[8..16], &[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
        assert_eq!(&png[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
        assert_eq!(&png[24..29], &[8, 6, 0, 0, 0]);
        assert_eq!(&png[29..33], &crc32(&png[12..29]).to_be_bytes());
        // IDAT：zlib 头 + 1 个 stored 块（5 字节原始数据）+ adler32
        let idat_len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        assert_eq!(&png[37..41], b"IDAT");
        let z = &png[41..41 + idat_len];
        assert_eq!(&z[..2], &[0x78, 0x01]);
        assert_eq!(&z[2..7], &[1, 5, 0, 0xFA, 0xFF]);
        assert_eq!(&z[7..12], &[0, 255, 0, 0, 128]);
        assert_eq!(&z[12..], &adler32(&[0, 255, 0, 0, 128]).to_be_bytes());
        // IEND
        assert_eq!(
            &png[png.len() - 12..],
            &[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]
        );
    }

    #[test]
    fn large_image_splits_stored_blocks() {
        let (w, h) = (200u32, 100u32);
        let png = encode_rgba(w, h, &vec![7u8; (w * h * 4) as usize]).unwrap();
        let idat_len = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        let z = &png[41..41 + idat_len];
        let raw_len = (w as usize * 4 + 1) * h as usize; // 80100 → 两个块
        assert_eq!(z.len(), 2 + raw_len + 2 * 5 + 4);
        assert_eq!(z[2], 0); // 第一个块不是最后一块
        assert_eq!(u16::from_le_bytes([z[3], z[4]]), 65_535);
        let second = 2 + 5 + 65_535;
        assert_eq!(z[second], 1);
        assert_eq!(
            u16::from_le_bytes([z[second + 1], z[second + 2]]) as usize,
            raw_len - 65_535
        );
    }

    #[test]
    fn rejects_bad_sizes() {
        assert!(encode_rgba(0, 1, &[]).is_none());
        assert!(encode_rgba(2, 2, &[0; 15]).is_none());
    }
}
