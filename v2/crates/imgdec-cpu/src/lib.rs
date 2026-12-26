//! Stateless CPU image decoder implementing [`ImageDecoderPort`].

use imgdec::{DecodedImage, ImageDecodeError, ImageDecoderPort};

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const MAX_DEFLATE_WINDOW: usize = 32_768;

/// Stateless CPU decoder implementing [`ImageDecoderPort`] for 8-bit PNG images.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuImageDecoder;

impl CpuImageDecoder {
    /// Creates a new stateless CPU image decoder.
    pub fn new() -> Self {
        Self
    }
}

impl ImageDecoderPort for CpuImageDecoder {
    fn decode_rgba8(
        &self,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
    ) -> Result<DecodedImage, ImageDecodeError> {
        if bytes.is_empty() {
            return Err(ImageDecodeError::EmptyInput);
        }
        if bytes.len() < PNG_SIGNATURE.len() || bytes[..8] != PNG_SIGNATURE {
            return Err(invalid("missing or invalid PNG signature"));
        }

        let mut pos = 8usize;
        let (ihdr_type, ihdr) = read_chunk(bytes, &mut pos)?;
        if ihdr_type != *b"IHDR" || ihdr.len() != 13 {
            return Err(invalid("first PNG chunk must be a 13-byte IHDR"));
        }

        let width = read_u32_be(&ihdr[0..4]);
        let height = read_u32_be(&ihdr[4..8]);
        // Guard header dimensions BEFORE allocating or decoding pixel buffers.
        if width == 0 || height == 0 || max_width == 0 || max_height == 0 || width > max_width || height > max_height {
            return Err(ImageDecodeError::DimensionsOutOfBounds { width, height, max_width, max_height });
        }

        let (bit_depth, color_type) = (ihdr[8], ihdr[9]);
        if bit_depth != 8 {
            return Err(invalid("only 8-bit PNG images are supported"));
        }
        let bpp = match color_type {
            0 => 1usize,
            2 => 3,
            4 => 2,
            6 => 4,
            _ => return Err(invalid("unsupported PNG color type")),
        };
        if ihdr[10] != 0 || ihdr[11] != 0 || ihdr[12] != 0 {
            return Err(invalid("unsupported PNG compression, filter, or interlace method"));
        }

        let (w, h) = (width as usize, height as usize);
        let row_bytes = w.checked_mul(bpp).ok_or_else(|| invalid("scanline width overflows usize"))?;
        let stride = row_bytes.checked_add(1).ok_or_else(|| invalid("scanline stride overflows usize"))?;
        let expected_len = stride.checked_mul(h).ok_or_else(|| invalid("filtered buffer size overflows usize"))?;
        let output_len = w
            .checked_mul(h)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| invalid("RGBA8 output buffer size overflows usize"))?;

        let mut idat = Vec::new();
        let mut saw_iend = false;
        while pos < bytes.len() {
            let (chunk_type, data) = read_chunk(bytes, &mut pos)?;
            match &chunk_type {
                b"IDAT" => idat.extend_from_slice(data),
                b"IEND" => {
                    if !data.is_empty() {
                        return Err(invalid("IEND chunk must be empty"));
                    }
                    saw_iend = true;
                    break;
                }
                _ => {}
            }
        }
        if !saw_iend {
            return Err(invalid("missing IEND chunk or truncated PNG stream"));
        }
        if idat.is_empty() {
            return Err(invalid("missing IDAT chunk"));
        }

        let filtered = decompress_zlib(&idat, expected_len)?;
        let raw = unfilter_scanlines(&filtered, h, row_bytes, bpp)?;
        let pixels_rgba8 = to_rgba8(&raw, w * h, color_type, output_len);
        Ok(DecodedImage { width, height, pixels_rgba8 })
    }
}

fn invalid(reason: impl Into<String>) -> ImageDecodeError {
    ImageDecodeError::InvalidInput { reason: reason.into() }
}

fn read_u32_be(s: &[u8]) -> u32 {
    u32::from_be_bytes([s[0], s[1], s[2], s[3]])
}

fn read_chunk<'a>(bytes: &'a [u8], pos: &mut usize) -> Result<([u8; 4], &'a [u8]), ImageDecodeError> {
    if bytes.len().saturating_sub(*pos) < 12 {
        return Err(invalid("truncated PNG chunk header"));
    }
    let len = read_u32_be(&bytes[*pos..*pos + 4]) as usize;
    let total = len.checked_add(12).ok_or_else(|| invalid("PNG chunk length overflows usize"))?;
    if bytes.len() - *pos < total {
        return Err(invalid("truncated PNG chunk payload"));
    }
    let (ts, ds, de) = (*pos + 4, *pos + 8, *pos + 8 + len);
    let chunk_type = [bytes[ts], bytes[ts + 1], bytes[ts + 2], bytes[ts + 3]];
    if crc32(&bytes[ts..de]) != read_u32_be(&bytes[de..de + 4]) {
        return Err(invalid("PNG chunk CRC mismatch"));
    }
    *pos = de + 4;
    Ok((chunk_type, &bytes[ds..de]))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in bytes {
        s1 = (s1 + b as u32) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn decompress_zlib(data: &[u8], expected_len: usize) -> Result<Vec<u8>, ImageDecodeError> {
    if data.len() < 6 {
        return Err(invalid("truncated zlib stream"));
    }
    let (cmf, flg) = (data[0], data[1]);
    if (cmf & 0x0F) != 8 || (cmf >> 4) > 7 || (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 {
        return Err(invalid("invalid zlib compression header"));
    }
    if (flg & 0x20) != 0 {
        return Err(invalid("zlib preset dictionary is not supported"));
    }
    let deflate_end = data.len() - 4;
    let mut reader = BitReader::new(&data[2..deflate_end]);
    let mut out = Vec::with_capacity(expected_len);

    loop {
        let bfinal = reader.read_bits(1)?;
        match reader.read_bits(2)? {
            0 => {
                reader.align_byte();
                let len = reader.read_u16_le()? as usize;
                let nlen = reader.read_u16_le()? as usize;
                if (len ^ 0xFFFF) != nlen {
                    return Err(invalid("stored DEFLATE block length mismatch"));
                }
                if out.len().saturating_add(len) > expected_len {
                    return Err(invalid("decompressed image exceeds expected size"));
                }
                out.extend_from_slice(reader.read_bytes(len)?);
            }
            1 => {
                let (ll, dist) = fixed_tables()?;
                decode_huffman_block(&mut reader, &ll, &dist, &mut out, expected_len)?;
            }
            2 => {
                let (ll, dist) = read_dynamic_tables(&mut reader)?;
                decode_huffman_block(&mut reader, &ll, &dist, &mut out, expected_len)?;
            }
            _ => return Err(invalid("reserved DEFLATE block type")),
        }
        if bfinal != 0 {
            break;
        }
    }

    if out.len() != expected_len {
        return Err(invalid("decompressed image size does not match IHDR"));
    }
    if adler32(&out) != read_u32_be(&data[deflate_end..]) {
        return Err(invalid("zlib Adler-32 checksum mismatch"));
    }
    Ok(out)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u64,
    bit_len: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, byte_pos: 0, bit_buf: 0, bit_len: 0 }
    }

    fn read_bits(&mut self, count: u32) -> Result<u32, ImageDecodeError> {
        if count == 0 {
            return Ok(0);
        }
        while self.bit_len <= 56 && self.byte_pos < self.data.len() {
            self.bit_buf |= u64::from(self.data[self.byte_pos]) << self.bit_len;
            self.byte_pos += 1;
            self.bit_len += 8;
        }
        if self.bit_len < count {
            return Err(invalid("unexpected end of DEFLATE stream"));
        }
        let val = (self.bit_buf & ((1u64 << count) - 1)) as u32;
        self.bit_buf >>= count;
        self.bit_len -= count;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_len % 8;
        self.bit_buf >>= drop;
        self.bit_len -= drop;
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], ImageDecodeError> {
        self.align_byte();
        let start = self.byte_pos.saturating_sub((self.bit_len / 8) as usize);
        self.bit_buf = 0;
        self.bit_len = 0;
        if self.data.len().saturating_sub(start) < len {
            return Err(invalid("truncated stored DEFLATE block"));
        }
        self.byte_pos = start + len;
        Ok(&self.data[start..start + len])
    }

    fn read_u16_le(&mut self) -> Result<u16, ImageDecodeError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
}

struct HuffTable {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Result<Self, ImageDecodeError> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len >= 16 {
                return Err(invalid("Huffman code length exceeds 15 bits"));
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }
        let (mut offsets, mut total) = ([0u16; 16], 0u16);
        for bits in 1..16 {
            offsets[bits] = total;
            total += counts[bits];
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                symbols[offsets[len as usize] as usize] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader<'_>) -> Result<u16, ImageDecodeError> {
        let (mut code, mut first, mut index) = (0u32, 0u32, 0usize);
        for bits in 1..16 {
            code |= reader.read_bits(1)?;
            let count = u32::from(self.counts[bits]);
            if code < first + count {
                return Ok(self.symbols[index + (code - first) as usize]);
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(invalid("invalid Huffman code in DEFLATE stream"))
    }
}

fn fixed_tables() -> Result<(HuffTable, HuffTable), ImageDecodeError> {
    let mut ll = [0u8; 288];
    ll[0..144].fill(8);
    ll[144..256].fill(9);
    ll[256..280].fill(7);
    ll[280..288].fill(8);
    Ok((HuffTable::from_lengths(&ll)?, HuffTable::from_lengths(&[5u8; 32])?))
}

fn read_dynamic_tables(reader: &mut BitReader<'_>) -> Result<(HuffTable, HuffTable), ImageDecodeError> {
    let (hlit, hdist, hclen) = (
        reader.read_bits(5)? as usize + 257,
        reader.read_bits(5)? as usize + 1,
        reader.read_bits(4)? as usize + 4,
    );
    if hlit > 286 || hdist > 30 {
        return Err(invalid("invalid dynamic Huffman table sizes"));
    }
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut code_lens = [0u8; 19];
    for &slot in ORDER.iter().take(hclen) {
        code_lens[slot] = reader.read_bits(3)? as u8;
    }
    let code_table = HuffTable::from_lengths(&code_lens)?;
    let total = hlit + hdist;
    let mut lengths = Vec::with_capacity(total);
    while lengths.len() < total {
        let (val, n) = match code_table.decode(reader)? {
            s @ 0..=15 => {
                lengths.push(s as u8);
                continue;
            }
            16 => {
                let prev = *lengths.last().ok_or_else(|| invalid("invalid Huffman repeat code"))?;
                (prev, reader.read_bits(2)? as usize + 3)
            }
            17 => (0, reader.read_bits(3)? as usize + 3),
            18 => (0, reader.read_bits(7)? as usize + 11),
            _ => return Err(invalid("invalid code-length Huffman symbol")),
        };
        let new_len = lengths.len() + n;
        if new_len > total {
            return Err(invalid("Huffman repeat code overflows table length"));
        }
        lengths.resize(new_len, val);
    }
    Ok((HuffTable::from_lengths(&lengths[..hlit])?, HuffTable::from_lengths(&lengths[hlit..total])?))
}

fn decode_huffman_block(
    reader: &mut BitReader<'_>,
    litlen: &HuffTable,
    dist: &HuffTable,
    out: &mut Vec<u8>,
    max_len: usize,
) -> Result<(), ImageDecodeError> {
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12_289, 16_385, 24_577,
    ];
    const DIST_EXTRA: [u32; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
    loop {
        match litlen.decode(reader)? {
            s @ 0..=255 => {
                if out.len() >= max_len {
                    return Err(invalid("decompressed image exceeds expected size"));
                }
                out.push(s as u8);
            }
            256 => return Ok(()),
            s @ 257..=285 => {
                let li = (s - 257) as usize;
                let len = LEN_BASE[li] + reader.read_bits(LEN_EXTRA[li])? as usize;
                let di = dist.decode(reader)? as usize;
                if di >= DIST_BASE.len() {
                    return Err(invalid("invalid DEFLATE distance symbol"));
                }
                let distance = DIST_BASE[di] + reader.read_bits(DIST_EXTRA[di])? as usize;
                if distance == 0 || distance > out.len() || distance > MAX_DEFLATE_WINDOW {
                    return Err(invalid("invalid DEFLATE back-reference distance"));
                }
                if out.len().saturating_add(len) > max_len {
                    return Err(invalid("decompressed image exceeds expected size"));
                }
                for _ in 0..len {
                    out.push(out[out.len() - distance]);
                }
            }
            _ => return Err(invalid("invalid DEFLATE literal/length symbol")),
        }
    }
}

fn unfilter_scanlines(filtered: &[u8], height: usize, row_bytes: usize, bpp: usize) -> Result<Vec<u8>, ImageDecodeError> {
    let stride = row_bytes + 1;
    let mut raw = vec![0u8; height * row_bytes];
    for y in 0..height {
        let filter_type = filtered[y * stride];
        let src = &filtered[y * stride + 1..(y + 1) * stride];
        let row = y * row_bytes;
        for x in 0..row_bytes {
            let a = if x >= bpp { raw[row + x - bpp] } else { 0 };
            let b = if y > 0 { raw[row - row_bytes + x] } else { 0 };
            let c = if y > 0 && x >= bpp { raw[row - row_bytes + x - bpp] } else { 0 };
            raw[row + x] = match filter_type {
                0 => src[x],
                1 => src[x].wrapping_add(a),
                2 => src[x].wrapping_add(b),
                3 => src[x].wrapping_add(((u16::from(a) + u16::from(b)) / 2) as u8),
                4 => src[x].wrapping_add(paeth(a, b, c)),
                _ => return Err(invalid("unsupported PNG scanline filter type")),
            };
        }
    }
    Ok(raw)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i32::from(a) + i32::from(b) - i32::from(c);
    let (pa, pb, pc) = ((p - i32::from(a)).abs(), (p - i32::from(b)).abs(), (p - i32::from(c)).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

fn to_rgba8(raw: &[u8], pixel_count: usize, color_type: u8, output_len: usize) -> Vec<u8> {
    if color_type == 6 {
        return raw.to_vec();
    }
    let mut out = Vec::with_capacity(output_len);
    match color_type {
        0 => raw.iter().take(pixel_count).for_each(|&g| out.extend_from_slice(&[g, g, g, 0xFF])),
        2 => raw.chunks_exact(3).for_each(|px| out.extend_from_slice(&[px[0], px[1], px[2], 0xFF])),
        4 => raw.chunks_exact(2).for_each(|px| out.extend_from_slice(&[px[0], px[0], px[0], px[1]])),
        _ => unreachable!(),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BitWriter {
        buf: Vec<u8>,
        cur: u8,
        bits: u8,
    }

    impl BitWriter {
        fn new() -> Self {
            Self { buf: Vec::new(), cur: 0, bits: 0 }
        }

        fn write_bits(&mut self, val: u32, count: u8) {
            for i in 0..count {
                self.cur |= (((val >> i) & 1) as u8) << self.bits;
                self.bits += 1;
                if self.bits == 8 {
                    self.buf.push(self.cur);
                    self.cur = 0;
                    self.bits = 0;
                }
            }
        }

        fn write_huff_2bit(&mut self, b0: u32, b1: u32) {
            self.write_bits(b0, 1);
            self.write_bits(b1, 1);
        }

        fn finish(mut self) -> Vec<u8> {
            if self.bits > 0 {
                self.buf.push(self.cur);
            }
            self.buf
        }
    }

    fn dynamic_header_with_overflow(repeat_sym: u8) -> Vec<u8> {
        let mut w = BitWriter::new();
        // hlit = 257 (0), hdist = 1 (0) => total = 258; hclen = 4 (0) => [16, 17, 18, 0]
        w.write_bits(0, 5);
        w.write_bits(0, 5);
        w.write_bits(0, 4);
        // Code lengths of 2 bits each for symbols 16, 17, 18, 0
        // Canonical order by symbol value: 0->(0,0), 16->(0,1), 17->(1,0), 18->(1,1)
        for _ in 0..4 {
            w.write_bits(2, 3);
        }
        match repeat_sym {
            16 => {
                // 1 literal (0) + 128 + 128 = 257, then repeat-prev by 3 => 260 > 258
                w.write_huff_2bit(0, 0);
                for _ in 0..2 {
                    w.write_huff_2bit(1, 1);
                    w.write_bits(117, 7);
                }
                w.write_huff_2bit(0, 1);
                w.write_bits(0, 2);
            }
            17 => {
                // 128 + 128 = 256, then repeat-zero-short by 3 => 259 > 258
                for _ in 0..2 {
                    w.write_huff_2bit(1, 1);
                    w.write_bits(117, 7);
                }
                w.write_huff_2bit(1, 0);
                w.write_bits(0, 3);
            }
            18 => {
                // 128 + 128 = 256, then repeat-zero-long by 11 => 267 > 258
                for _ in 0..2 {
                    w.write_huff_2bit(1, 1);
                    w.write_bits(117, 7);
                }
                w.write_huff_2bit(1, 1);
                w.write_bits(0, 7);
            }
            _ => unreachable!(),
        }
        w.finish()
    }

    #[test]
    fn dynamic_huffman_repeat_overflow_returns_invalid_input() {
        for sym in [16u8, 17, 18] {
            let data = dynamic_header_with_overflow(sym);
            let mut reader = BitReader::new(&data);
            let err = read_dynamic_tables(&mut reader).err().expect("overflow must fail");
            assert!(
                matches!(err, ImageDecodeError::InvalidInput { .. }),
                "expected InvalidInput for repeat symbol {sym}, got {err:?}"
            );
        }
    }
}
