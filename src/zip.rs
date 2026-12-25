//! Reads one small file out of a zip: the mod lists the options of the packs in
//! `resourcepacks` when the game starts, before the game has opened any of them.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// No `pack.mcmeta` is near this; a file that claims more is not read.
const LARGEST: usize = 1 << 20;

pub fn read(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let length = file.seek(SeekFrom::End(0)).ok()?;
    // The end record is the last thing in the file, before a comment of at most 64 KiB.
    let tail = length.min(65_557);
    let end = part(&mut file, length - tail, usize::try_from(tail).ok()?)?;
    let at = end.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let directory = part(&mut file, u64::from(u32_at(&end, at + 16)?), u32_at(&end, at + 12)? as usize)?;
    let mut at = 0;
    while directory.get(at..at + 4)? == b"PK\x01\x02" {
        let [name_len, extra, comment] = [28, 30, 32].map(|o| u16_at(&directory, at + o).map(usize::from));
        let (name_len, extra, comment) = (name_len?, extra?, comment?);
        if directory.get(at + 46..at + 46 + name_len)? == name.as_bytes() {
            let method = u16_at(&directory, at + 10)?;
            let [packed, size] = [20, 24].map(|o| u32_at(&directory, at + o).map(|n| n as usize));
            let (packed, size) = (packed?, size?);
            if packed > LARGEST || size > LARGEST {
                return None;
            }
            let start = u64::from(u32_at(&directory, at + 42)?);
            let local = part(&mut file, start, 30)?;
            let skip = 30 + u64::from(u16_at(&local, 26)?) + u64::from(u16_at(&local, 28)?);
            let data = part(&mut file, start + skip, packed)?;
            return match method {
                0 => Some(data),
                8 => inflate(&data, size),
                _ => None,
            };
        }
        at += 46 + name_len + extra + comment;
    }
    None
}

fn part(file: &mut File, at: u64, length: usize) -> Option<Vec<u8>> {
    // Read through `take`, so a false length in the file reserves no memory.
    file.seek(SeekFrom::Start(at)).ok()?;
    let mut out = Vec::new();
    file.take(length as u64).read_to_end(&mut out).ok()?;
    (out.len() == length).then_some(out)
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Option<usize> {
        let mut out = 0;
        for i in 0..count {
            let byte = self.bytes.get(self.at / 8)?;
            out |= usize::from(byte >> (self.at % 8) & 1) << i;
            self.at += 1;
        }
        Some(out)
    }
}

/// A canonical Huffman code: how many symbols each length has, and the symbols in order.
struct Code {
    counts: [usize; 16],
    symbols: Vec<usize>,
}

impl Code {
    fn new(lengths: &[usize]) -> Code {
        let mut counts = [0; 16];
        for &length in lengths {
            counts[length] += 1;
        }
        counts[0] = 0;
        let mut symbols: Vec<usize> = (0..lengths.len()).filter(|&s| lengths[s] > 0).collect();
        symbols.sort_by_key(|&s| lengths[s]);
        Code { counts, symbols }
    }

    fn read(&self, bits: &mut Bits<'_>) -> Option<usize> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in &self.counts[1..] {
            code |= bits.take(1)?;
            if code < first + count {
                return self.symbols.get(index + (code - first)).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

const LENGTHS: [(usize, u32); 29] = [
    (3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1),
    (19, 2), (23, 2), (27, 2), (31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4),
    (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0),
];

fn inflate(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut bits = Bits { bytes: data, at: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = bits.take(1)? == 1;
        let (symbols, distances) = match bits.take(2)? {
            0 => {
                let at = bits.at.div_ceil(8);
                let length = usize::from(u16_at(data, at)?);
                out.extend_from_slice(data.get(at + 4..at + 4 + length)?);
                bits.at = (at + 4 + length) * 8;
                if last {
                    break;
                }
                continue;
            }
            1 => {
                let lengths: Vec<usize> = (0..288)
                    .map(|s| match s {
                        0..144 => 8,
                        144..256 => 9,
                        256..280 => 7,
                        _ => 8,
                    })
                    .collect();
                (Code::new(&lengths), Code::new(&[5; 30]))
            }
            2 => {
                let literals = bits.take(5)? + 257;
                let total = literals + bits.take(5)? + 1;
                let mut order = [0; 19];
                for i in 0..bits.take(4)? + 4 {
                    let place = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15][i];
                    order[place] = bits.take(3)?;
                }
                let code = Code::new(&order);
                let mut lengths = Vec::new();
                while lengths.len() < total {
                    let (value, times) = match code.read(&mut bits)? {
                        16 => (*lengths.last()?, bits.take(2)? + 3),
                        17 => (0, bits.take(3)? + 3),
                        18 => (0, bits.take(7)? + 11),
                        length => (length, 1),
                    };
                    lengths.extend(std::iter::repeat_n(value, times));
                }
                (Code::new(&lengths[..literals]), Code::new(lengths.get(literals..total)?))
            }
            _ => return None,
        };
        loop {
            match symbols.read(&mut bits)? {
                256 => break,
                byte if byte < 256 => out.push(byte as u8),
                symbol => {
                    let &(base, extra) = LENGTHS.get(symbol - 257)?;
                    let length = base + bits.take(extra)?;
                    let symbol = distances.read(&mut bits)?;
                    let distance = if symbol < 4 {
                        symbol + 1
                    } else {
                        let extra = (symbol / 2 - 1) as u32;
                        ((2 + symbol % 2) << extra) + 1 + bits.take(extra)?
                    };
                    let from = out.len().checked_sub(distance)?;
                    for i in from..from + length {
                        out.push(out[i]);
                    }
                }
            }
            if out.len() > size {
                return None;
            }
        }
        if last {
            break;
        }
    }
    (out.len() == size).then_some(out)
}
