//! WonRun: compact mutable columns after the initial bulk build.
//! Keep the scan buffer and name order untouched. A random read decodes
//! only one integer. A width change moves at most one 256-row block.
use super::store::ComponentBytes;
use crate::types::{Frn, NIL};

const ROWS: usize = 256;
const GROUP: usize = 16;

pub(super) trait Value: Copy {
    fn encode(self, row: usize) -> u64;
    fn decode(v: u64, row: usize) -> Self;
}

fn zigzag(v: u64) -> u64 {
    (v << 1) ^ ((v as i64 >> 63) as u64)
}
fn unzig(v: u64) -> u64 {
    (v >> 1) ^ (0u64.wrapping_sub(v & 1))
}

// The null link is common. Nearby siblings and parents take one or two bytes.
impl Value for u32 {
    fn encode(self, row: usize) -> u64 {
        if self == NIL {
            0
        } else {
            1 + zigzag((self as u64).wrapping_sub(row as u64))
        }
    }
    fn decode(v: u64, row: usize) -> Self {
        if v == 0 {
            NIL
        } else {
            unzig(v - 1).wrapping_add(row as u64) as u32
        }
    }
}
// NTFS file references have a 48-bit record number and a 16-bit sequence.
// Encode the signed row delta modulo 2^48. Keep the uncommon high byte
// of the sequence at the top so the common case only pays for one byte.
const RECORD: u64 = (1 << 48) - 1;
impl Value for Frn {
    fn encode(self, row: usize) -> u64 {
        let delta = (self.0 & RECORD).wrapping_sub(row as u64);
        let signed = ((delta << 16) as i64 >> 16) as u64;
        (self.0 & (0xff << 56)) | (zigzag(signed) << 8) | ((self.0 >> 48) & 0xff)
    }
    fn decode(v: u64, row: usize) -> Self {
        let record = unzig((v >> 8) & RECORD).wrapping_add(row as u64) & RECORD;
        Frn((v & (0xff << 56)) | ((v & 0xff) << 48) | record)
    }
}
impl Value for u64 {
    fn encode(self, _: usize) -> u64 {
        self.wrapping_add(1)
    }
    fn decode(v: u64, _: usize) -> Self {
        v.wrapping_sub(1)
    }
}
impl Value for i64 {
    fn encode(self, _: usize) -> u64 {
        (self ^ i64::MIN) as u64
    }
    fn decode(v: u64, _: usize) -> Self {
        v as i64 ^ i64::MIN
    }
}

#[derive(Debug, Default)]
struct Block {
    // Metadata and payload share one allocation. All-default blocks need none.
    data: Vec<u8>,
}
// A group uses a presence mask plus one bit width for nonzero values.
// The widths are local to 16 rows so a large value cannot widen a column.
// The offset in bytes makes random access independent of preceding groups.
const GROUPS: usize = ROWS / GROUP;
const HEADER: usize = GROUPS * 5;
const END_PAD: usize = 8;
fn bits(v: u64) -> usize {
    64 - v.leading_zeros() as usize
}

fn put_word(bytes: &mut [u8], bit: usize, width: usize, value: u64) {
    let pos = bit / 8;
    let shift = bit % 8;
    let len = (width + shift).div_ceil(8);
    let mut word = [0u8; 16];
    word[..len].copy_from_slice(&bytes[pos..pos + len]);
    let mask = ((1u128 << width) - 1) << shift;
    let updated = (u128::from_le_bytes(word) & !mask) | ((value as u128) << shift);
    bytes[pos..pos + len].copy_from_slice(&updated.to_le_bytes()[..len]);
}

impl Block {
    fn pack<T: Value>(values: &[T], base: usize) -> Self {
        let mut buf = [0; HEADER + ROWS * 8 + END_PAD];
        let mut end = HEADER;
        for (g, chunk) in values.chunks_exact(GROUP).enumerate() {
            let mut group = [0; GROUP];
            for (j, &v) in chunk.iter().enumerate() {
                group[j] = v.encode(base + g * GROUP + j);
            }
            let (mask, width, len) = Self::write_group(&mut buf[end..], &group);
            Self::header(&mut buf, g, end, mask, width);
            end += len;
        }
        if end == HEADER {
            Self::default()
        } else {
            Self {
                data: buf[..end + END_PAD].to_vec(),
            }
        }
    }
    fn header(data: &mut [u8], g: usize, start: usize, mask: u16, width: usize) {
        let p = g * 5;
        data[p..p + 2].copy_from_slice(&(start as u16).to_le_bytes());
        data[p + 2..p + 4].copy_from_slice(&mask.to_le_bytes());
        data[p + 4] = width as u8;
    }
    fn write_group(buf: &mut [u8], values: &[u64; GROUP]) -> (u16, usize, usize) {
        let width = bits(values.iter().copied().fold(0, |a, b| a | b));
        let mut mask = 0u16;
        let mut end = 0;
        for (i, &value) in values.iter().enumerate() {
            if value != 0 {
                mask |= 1 << i;
                put_word(buf, end, width, value);
                end += width;
            }
        }
        (mask, width, end.div_ceil(8))
    }
    fn location(&self, g: usize) -> (usize, u16, usize) {
        let p = g * 5;
        let b = &self.data[p..p + 5];
        (
            u16::from_le_bytes([b[0], b[1]]) as usize,
            u16::from_le_bytes([b[2], b[3]]),
            b[4] as usize,
        )
    }
    #[inline]
    fn get(&self, j: usize) -> u64 {
        if self.data.is_empty() {
            return 0;
        }
        let (start, mask, width) = self.location(j / GROUP);
        let flag = 1u16 << (j % GROUP);
        if mask & flag == 0 {
            return 0;
        }
        let bit = (mask & (flag - 1)).count_ones() as usize * width;
        let pos = start + bit / 8;
        let shift = bit % 8;
        // Eight trailing bytes make the last unaligned word safe to read.
        let mut v = u64::from_le_bytes(self.data[pos..pos + 8].try_into().unwrap()) >> shift;
        if shift + width > 64 {
            v |= (self.data[pos + 8] as u64) << (64 - shift);
        }
        v & (u64::MAX >> (64 - width))
    }
    fn set(&mut self, j: usize, v: u64) {
        if self.data.is_empty() {
            if v == 0 {
                return;
            }
            self.data.resize(HEADER + END_PAD, 0);
            for g in 0..GROUPS {
                Self::header(&mut self.data, g, HEADER, 0, 0);
            }
        }
        let g = j / GROUP;
        let (start, mask, width) = self.location(g);
        let flag = 1u16 << (j % GROUP);
        if mask & flag == 0 && v == 0 {
            return;
        }
        if mask & flag != 0 && bits(v) <= width {
            let bit = (mask & (flag - 1)).count_ones() as usize * width;
            put_word(&mut self.data[start..], bit, width, v);
            return;
        }
        let old = (mask.count_ones() as usize * width).div_ceil(8);
        let mut values = std::array::from_fn(|i| self.get(g * GROUP + i));
        values[j % GROUP] = v;
        let mut buf = [0; GROUP * 8];
        let (new_mask, new_width, new) = Self::write_group(&mut buf, &values);
        if old != new {
            let len = self.data.len();
            if new > old {
                if self.data.capacity() < len + new - old {
                    self.data.reserve_exact((new - old).max(16));
                }
                self.data.resize(len + new - old, 0);
            }
            self.data.copy_within(start + old..len, start + new);
            self.data.truncate(len + new - old);
            for k in g + 1..GROUPS {
                let (off, m, w) = self.location(k);
                Self::header(&mut self.data, k, off + new - old, m, w);
            }
        }
        Self::header(&mut self.data, g, start, new_mask, new_width);
        self.data[start..start + new].copy_from_slice(&buf[..new]);
    }
}

#[derive(Debug, Default)]
pub(super) struct Packed<T> {
    pub(super) tail: Vec<T>,
    blocks: Vec<Block>,
    sealed: bool,
}
impl<T: Value> Packed<T> {
    pub(super) fn capacity(&self) -> usize {
        self.blocks.len() * ROWS + self.tail.capacity()
    }
    pub(super) fn len(&self) -> usize {
        self.blocks.len() * ROWS + self.tail.len()
    }
    pub(super) fn get(&self, i: usize) -> T {
        if let Some(b) = self.blocks.get(i / ROWS) {
            T::decode(b.get(i % ROWS), i)
        } else {
            self.tail[i - self.blocks.len() * ROWS]
        }
    }
    pub(super) fn set(&mut self, i: usize, v: T) {
        if let Some(b) = self.blocks.get_mut(i / ROWS) {
            b.set(i % ROWS, v.encode(i))
        } else {
            self.tail[i - self.blocks.len() * ROWS] = v
        }
    }
    pub(super) fn push(&mut self, v: T) {
        self.tail.push(v);
        if self.sealed && self.tail.len() == ROWS {
            self.blocks
                .push(Block::pack(&self.tail, self.blocks.len() * ROWS));
            self.tail.clear();
        }
    }
    pub(super) fn seal(&mut self) {
        self.sealed = true;
        self.blocks.reserve_exact(self.tail.len() / ROWS);
        for values in self.tail.chunks_exact(ROWS) {
            self.blocks
                .push(Block::pack(values, self.blocks.len() * ROWS));
        }
        let cut = self.tail.len() / ROWS * ROWS;
        self.tail = self.tail.split_off(cut);
    }
    pub(super) fn memory(&self) -> ComponentBytes {
        let mut m = ComponentBytes::of_vec(&self.tail) + ComponentBytes::of_vec(&self.blocks);
        for b in &self.blocks {
            m = m + ComponentBytes::of_vec(&b.data);
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check<T: Value + Default + Eq + std::fmt::Debug>(edge: &[T]) {
        let mut col = Packed::<T>::default();
        let mut model = vec![edge[0]; ROWS * 3 + 1];
        for &v in &model {
            col.push(v);
        }
        col.seal();
        for i in 0..ROWS * 2 {
            let v = edge[i % edge.len()];
            col.push(v);
            model.push(v);
        }
        let mut seed = 1341u32;
        for n in 0..15000 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let pos = seed as usize % model.len();
            let value = edge[n % edge.len()];
            col.set(pos, value);
            model[pos] = value;
            assert_eq!(col.get(pos), value);
            if n % 1000 == 0 {
                for (i, v) in model.iter().enumerate() {
                    assert_eq!(col.get(i), *v)
                }
            }
        }
    }
    #[test]
    fn sealed_reads_and_width_changes_match_plain_rows() {
        check(&[NIL, 0, 1, 255, 256, 65535, 65536, NIL - 1]);
        check(&[
            u64::MAX,
            0,
            254,
            255,
            256,
            65535,
            1 << 24,
            1 << 32,
            1 << 40,
            1 << 48,
            1 << 56,
            u64::MAX - 1,
        ]);
        check(&[i64::MIN, i64::MAX, 0, -1, 134388693010214836]);
        check(&[
            Frn(5),
            Frn(0),
            Frn(0xFFFF_0000_0000_0005),
            Frn(u64::MAX),
            Frn(1 << 47),
            Frn(0x12ab_8000_0000_0300),
            Frn(0xff00_7fff_ffff_ffff),
        ]);
    }
}
