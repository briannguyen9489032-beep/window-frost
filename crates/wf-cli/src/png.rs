//! Pure-Rust PNG encoder (uncompressed DEFLATE stored blocks) and BGRA compositing.

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const MAX_DEFLATE_BLOCK: usize = 65_535;

/// Composites a premultiplied BGRA overlay onto an opaque RGBA backdrop into RGBA output.
pub fn composite_premul_bgra_over_backdrop(
    overlay_bgra: &[u8],
    backdrop_rgba: &[u8],
    width: usize,
    height: usize,
) -> Result<Vec<u8>, String> {
    let pixel_count = width
        .checked_mul(height)
        .ok_or_else(|| "image pixel count overflow".to_string())?;
    let expected_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "image byte length overflow".to_string())?;

    if overlay_bgra.len() != expected_bytes || backdrop_rgba.len() != expected_bytes {
        return Err(format!(
            "buffer size mismatch: expected {expected_bytes}, got overlay={} backdrop={}",
            overlay_bgra.len(),
            backdrop_rgba.len()
        ));
    }

    let mut out = vec![0u8; expected_bytes];
    for idx in (0..expected_bytes).step_by(4) {
        let src_b = u16::from(overlay_bgra[idx]);
        let src_g = u16::from(overlay_bgra[idx + 1]);
        let src_r = u16::from(overlay_bgra[idx + 2]);
        let src_a = u16::from(overlay_bgra[idx + 3]);

        let inv_a = 255u16.saturating_sub(src_a);
        let bg_r = u16::from(backdrop_rgba[idx]);
        let bg_g = u16::from(backdrop_rgba[idx + 1]);
        let bg_b = u16::from(backdrop_rgba[idx + 2]);

        out[idx] = (src_r + (bg_r * inv_a + 127) / 255).min(255) as u8;
        out[idx + 1] = (src_g + (bg_g * inv_a + 127) / 255).min(255) as u8;
        out[idx + 2] = (src_b + (bg_b * inv_a + 127) / 255).min(255) as u8;
        out[idx + 3] = 255;
    }
    Ok(out)
}

/// Encodes an 8-bit RGBA image buffer into a valid PNG byte stream.
pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("PNG dimensions must be non-zero".to_string());
    }
    let w = width as usize;
    let h = height as usize;
    let row_bytes = w
        .checked_mul(4)
        .ok_or_else(|| "PNG row byte length overflow".to_string())?;
    let expected_len = row_bytes
        .checked_mul(h)
        .ok_or_else(|| "PNG image byte length overflow".to_string())?;
    if rgba.len() != expected_len {
        return Err(format!(
            "RGBA length mismatch: expected {expected_len}, got {}",
            rgba.len()
        ));
    }

    let raw_row_len = row_bytes
        .checked_add(1)
        .ok_or_else(|| "PNG scanline length overflow".to_string())?;
    let raw_len = raw_row_len
        .checked_mul(h)
        .ok_or_else(|| "PNG raw stream length overflow".to_string())?;

    let mut raw = Vec::with_capacity(raw_len);
    for row in rgba.chunks_exact(row_bytes) {
        raw.push(0); // PNG filter type 0 (None)
        raw.extend_from_slice(row);
    }

    let zlib = encode_zlib_stored(&raw);
    let mut png = Vec::with_capacity(PNG_SIGNATURE.len() + 25 + 12 + zlib.len() + 12);
    png.extend_from_slice(&PNG_SIGNATURE);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // 8-bit depth
    ihdr[9] = 6; // RGBA color type
    ihdr[10] = 0; // Deflate compression
    ihdr[11] = 0; // Standard filtering
    ihdr[12] = 0; // Non-interlaced
    write_chunk(&mut png, b"IHDR", &ihdr);
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

fn encode_zlib_stored(raw: &[u8]) -> Vec<u8> {
    let block_count = if raw.is_empty() {
        1
    } else {
        raw.len().div_ceil(MAX_DEFLATE_BLOCK)
    };
    let mut out = Vec::with_capacity(2 + raw.len() + block_count * 5 + 4);
    out.push(0x78); // CMF: 32K window, deflate
    out.push(0x01); // FLG: no dict, fastest, FCHECK valid (0x7801 % 31 == 0)

    if raw.is_empty() {
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    } else {
        let mut offset = 0usize;
        while offset < raw.len() {
            let remaining = raw.len() - offset;
            let len = remaining.min(MAX_DEFLATE_BLOCK);
            let is_final = offset + len == raw.len();
            out.push(u8::from(is_final));
            let len_u16 = len as u16;
            out.extend_from_slice(&len_u16.to_le_bytes());
            out.extend_from_slice(&(!len_u16).to_le_bytes());
            out.extend_from_slice(&raw[offset..offset + len]);
            offset += len;
        }
    }

    let adler = adler32(raw);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn write_chunk(dst: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    dst.extend_from_slice(&(data.len() as u32).to_be_bytes());
    dst.extend_from_slice(tag);
    dst.extend_from_slice(data);
    let mut crc = crc32_update(0xFFFF_FFFF, tag);
    crc = crc32_update(crc, data);
    dst.extend_from_slice(&(crc ^ 0xFFFF_FFFF).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD_ADLER;
        s2 = (s2 + s1) % MOD_ADLER;
    }
    (s2 << 16) | s1
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::{
        PNG_SIGNATURE, adler32, composite_premul_bgra_over_backdrop, crc32_update, encode_rgba_png,
    };

    fn verify_chunk_crc(png: &[u8], offset: usize) -> usize {
        let len = u32::from_be_bytes(png[offset..offset + 4].try_into().unwrap()) as usize;
        let tag = &png[offset + 4..offset + 8];
        let data = &png[offset + 8..offset + 8 + len];
        let expected_crc =
            u32::from_be_bytes(png[offset + 8 + len..offset + 12 + len].try_into().unwrap());
        let mut crc = crc32_update(0xFFFF_FFFF, tag);
        crc = crc32_update(crc, data);
        assert_eq!(crc ^ 0xFFFF_FFFF, expected_crc);
        offset + 12 + len
    }

    #[test]
    fn encodes_valid_multi_block_png_with_valid_crcs() {
        // 200x200 image -> 160,200 raw bytes, spanning 3 DEFLATE stored blocks.
        let rgba = vec![128u8; 200 * 200 * 4];
        let png = encode_rgba_png(200, 200, &rgba).expect("valid PNG encoding");
        assert_eq!(&png[..8], &PNG_SIGNATURE);

        let after_ihdr = verify_chunk_crc(&png, 8);
        assert_eq!(&png[12..16], b"IHDR");

        let after_idat = verify_chunk_crc(&png, after_ihdr);
        assert_eq!(&png[after_ihdr + 4..after_ihdr + 8], b"IDAT");

        let after_iend = verify_chunk_crc(&png, after_idat);
        assert_eq!(&png[after_idat + 4..after_idat + 8], b"IEND");
        assert_eq!(after_iend, png.len());
    }

    #[test]
    fn rejects_invalid_dimensions_and_mismatched_buffers() {
        assert!(encode_rgba_png(0, 10, &[]).is_err());
        assert!(encode_rgba_png(10, 10, &[0u8; 16]).is_err());
        assert!(composite_premul_bgra_over_backdrop(&[0u8; 4], &[0u8; 8], 1, 1).is_err());
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
