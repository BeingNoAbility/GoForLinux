//! Minimal, zero-C-dependency pure-Rust RFC 1952 GZIP / RFC 1951 DEFLATE decompressor
//! with mandatory CRC-32 + ISIZE verification and bounded output size protection.

use std::io;

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_cnt: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8], start: usize) -> Self {
        Self {
            data,
            byte_pos: start,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn ensure_bits(&mut self, n: u8) -> io::Result<()> {
        while self.bit_cnt < n {
            let b = *self.data.get(self.byte_pos).ok_or_else(|| {
                io::Error::new(io::ErrorKind::UnexpectedEof, "truncated deflate bitstream")
            })?;
            self.byte_pos += 1;
            self.bit_buf |= u32::from(b) << self.bit_cnt;
            self.bit_cnt += 8;
        }
        Ok(())
    }

    fn read_bits(&mut self, n: u8) -> io::Result<u32> {
        if n == 0 {
            return Ok(0);
        }
        self.ensure_bits(n)?;
        let mask = (1u32 << n) - 1;
        let val = self.bit_buf & mask;
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop_bits = self.bit_cnt % 8;
        self.bit_buf >>= drop_bits;
        self.bit_cnt -= drop_bits;
    }

    fn read_u16_aligned(&mut self) -> io::Result<u16> {
        self.align_byte();
        let lo = self.read_bits(8)? as u16;
        let hi = self.read_bits(8)? as u16;
        Ok(lo | (hi << 8))
    }

    fn read_exact_aligned(&mut self, len: usize, out: &mut Vec<u8>) -> io::Result<()> {
        self.align_byte();
        if self.bit_cnt >= 8 && len > 0 {
            let mut rem = len;
            while self.bit_cnt >= 8 && rem > 0 {
                out.push((self.bit_buf & 0xFF) as u8);
                self.bit_buf >>= 8;
                self.bit_cnt -= 8;
                rem -= 1;
            }
            if rem == 0 {
                return Ok(());
            }
            let slice = self
                .data
                .get(self.byte_pos..self.byte_pos + rem)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "truncated stored deflate block",
                    )
                })?;
            out.extend_from_slice(slice);
            self.byte_pos += rem;
            return Ok(());
        }
        let slice = self
            .data
            .get(self.byte_pos..self.byte_pos + len)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated stored deflate block",
                )
            })?;
        out.extend_from_slice(slice);
        self.byte_pos += len;
        Ok(())
    }

    fn consumed_bytes(&self) -> usize {
        self.byte_pos - usize::from(self.bit_cnt / 8)
    }
}

struct HuffTable {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn build(lengths: &[u8]) -> io::Result<Self> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid Huffman code length > 15",
                ));
            }
            if len > 0 {
                counts[usize::from(len)] += 1;
            }
        }

        let mut left = 1i32;
        for c in &counts[1..] {
            left <<= 1;
            left -= i32::from(*c);
            if left < 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "over-subscribed Huffman tree",
                ));
            }
        }

        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for len in 1..=15 {
            offsets[len] = total;
            total += counts[len];
        }

        let mut symbols = vec![0u16; usize::from(total)];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = usize::from(offsets[usize::from(len)]);
                offsets[usize::from(len)] += 1;
                symbols[idx] = sym as u16;
            }
        }

        Ok(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> io::Result<u16> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 1..=15usize {
            let bit = br.read_bits(1)? as i32;
            code |= bit;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return self
                    .symbols
                    .get(index + (code - first) as usize)
                    .copied()
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidData, "invalid Huffman symbol index")
                    });
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid Huffman code",
        ))
    }
}

fn fixed_tables() -> io::Result<(HuffTable, HuffTable)> {
    let mut lit = [0u8; 288];
    lit[..144].fill(8);
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    lit[280..288].fill(8);
    let dist = [5u8; 32];
    Ok((HuffTable::build(&lit)?, HuffTable::build(&dist)?))
}

fn read_dynamic_tables(br: &mut BitReader<'_>) -> io::Result<(HuffTable, HuffTable)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let hlit = br.read_bits(5)? as usize + 257;
    let hdist = br.read_bits(5)? as usize + 1;
    let hclen = br.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid dynamic Huffman header counts",
        ));
    }

    let mut code_lens = [0u8; 19];
    for &slot in &ORDER[..hclen] {
        code_lens[slot] = br.read_bits(3)? as u8;
    }
    let code_table = HuffTable::build(&code_lens)?;

    let total = hlit + hdist;
    let mut lens = Vec::with_capacity(total);
    while lens.len() < total {
        let sym = code_table.decode(br)?;
        match sym {
            0..=15 => lens.push(sym as u8),
            16 => {
                let prev = *lens.last().ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "repeat code 16 with no previous",
                    )
                })?;
                let rep = br.read_bits(2)? as usize + 3;
                if lens.len() + rep > total {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Huffman length repeat overflow",
                    ));
                }
                lens.resize(lens.len() + rep, prev);
            }
            17 => {
                let rep = br.read_bits(3)? as usize + 3;
                if lens.len() + rep > total {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Huffman zero repeat overflow",
                    ));
                }
                lens.resize(lens.len() + rep, 0);
            }
            18 => {
                let rep = br.read_bits(7)? as usize + 11;
                if lens.len() + rep > total {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Huffman long zero repeat overflow",
                    ));
                }
                lens.resize(lens.len() + rep, 0);
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid code-length symbol",
                ));
            }
        }
    }

    let lit_table = HuffTable::build(&lens[..hlit])?;
    let dist_slice = &lens[hlit..];
    let dist_table = if dist_slice.iter().all(|&x| x == 0) {
        HuffTable::build(&[0u8; 1])?
    } else {
        HuffTable::build(dist_slice)?
    };
    Ok((lit_table, dist_table))
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Decompress an RFC 1952 GZIP buffer with a hard `max_output_bytes` safety ceiling.
pub fn gunzip_bounded(gz: &[u8], max_output_bytes: usize) -> io::Result<Vec<u8>> {
    if gz.len() < 18 || gz[0] != 0x1f || gz[1] != 0x8b || gz[2] != 8 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a valid DEFLATE-compressed gzip stream",
        ));
    }
    let flg = gz[3];
    let mut pos = 10usize;

    // FEXTRA
    if (flg & 0x04) != 0 {
        if pos + 2 > gz.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated gzip FEXTRA",
            ));
        }
        let xlen = usize::from(u16::from_le_bytes([gz[pos], gz[pos + 1]]));
        pos = pos.saturating_add(2 + xlen);
    }
    // FNAME
    if (flg & 0x08) != 0 {
        while pos < gz.len() && gz[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    // FCOMMENT
    if (flg & 0x10) != 0 {
        while pos < gz.len() && gz[pos] != 0 {
            pos += 1;
        }
        pos += 1;
    }
    // FHCRC
    if (flg & 0x02) != 0 {
        pos += 2;
    }
    if pos + 8 > gz.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "truncated gzip header",
        ));
    }

    let mut br = BitReader::new(gz, pos);
    let mut out = Vec::new();

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                let len = usize::from(br.read_u16_aligned()?);
                let nlen = usize::from(br.read_u16_aligned()?);
                if (len ^ 0xFFFF) != nlen {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "corrupt stored block length complement",
                    ));
                }
                if out.len() + len > max_output_bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("decompressed gzip exceeds {max_output_bytes}-byte safety cap"),
                    ));
                }
                br.read_exact_aligned(len, &mut out)?;
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    fixed_tables()?
                } else {
                    read_dynamic_tables(&mut br)?
                };
                loop {
                    let sym = lit_table.decode(&mut br)?;
                    if sym < 256 {
                        if out.len() >= max_output_bytes {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!(
                                    "decompressed gzip exceeds {max_output_bytes}-byte safety cap"
                                ),
                            ));
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let lidx = usize::from(sym - 257);
                        if lidx >= LEN_BASE.len() {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid deflate length symbol",
                            ));
                        }
                        let match_len =
                            usize::from(LEN_BASE[lidx]) + br.read_bits(LEN_EXTRA[lidx])? as usize;
                        if out.len() + match_len > max_output_bytes {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                format!(
                                    "decompressed gzip exceeds {max_output_bytes}-byte safety cap"
                                ),
                            ));
                        }
                        let dsym = usize::from(dist_table.decode(&mut br)?);
                        if dsym >= DIST_BASE.len() {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "invalid deflate distance symbol",
                            ));
                        }
                        let dist =
                            usize::from(DIST_BASE[dsym]) + br.read_bits(DIST_EXTRA[dsym])? as usize;
                        if dist == 0 || dist > out.len() {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "deflate back-reference precedes output start",
                            ));
                        }
                        for _ in 0..match_len {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid deflate block type 3",
                ));
            }
        }
        if bfinal == 1 {
            break;
        }
    }

    br.align_byte();
    let end = br.consumed_bytes();
    if end + 8 > gz.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "truncated gzip trailer",
        ));
    }
    let expected_crc = u32::from_le_bytes([gz[end], gz[end + 1], gz[end + 2], gz[end + 3]]);
    let expected_isize = u32::from_le_bytes([gz[end + 4], gz[end + 5], gz[end + 6], gz[end + 7]]);

    let actual_crc = crc32fast::hash(&out);
    if actual_crc != expected_crc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("gzip CRC-32 mismatch: expected {expected_crc:#010x}, got {actual_crc:#010x}"),
        ));
    }
    if (out.len() as u32) != expected_isize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "gzip ISIZE mismatch: expected {expected_isize}, got {}",
                out.len()
            ),
        ));
    }

    Ok(out)
}
