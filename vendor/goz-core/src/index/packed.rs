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
const HEADER: usize = ROWS / 2 + 2 * (ROWS / GROUP);
fn width(v: u64) -> usize {
    8 - v.leading_zeros() as usize / 8
}
impl Block {
    fn pack<T: Value>(values: &[T], base: usize) -> Self {
        let mut bytes = [0u8; HEADER + ROWS * 8];
        let mut end = HEADER;
        for (j, &v) in values.iter().enumerate() {
            if j % GROUP == 0 {
                let at = ROWS / 2 + 2 * (j / GROUP);
                bytes[at..at + 2].copy_from_slice(&(end as u16).to_le_bytes());
            }
            let code = v.encode(base + j);
            let len = width(code);
            bytes[j / 2] |= (len as u8) << ((j % 2) * 4);
            bytes[end..end + len].copy_from_slice(&code.to_le_bytes()[..len]);
            end += len;
        }
        if end == HEADER {
            Self::default()
        } else {
            Self {
                data: bytes[..end].to_vec(),
            }
        }
    }
    // Prefix sum of the preceding 0..15 lengths (each 0..8), in one word.
    fn location(&self, j: usize) -> (usize, usize) {
        let g = j / GROUP;
        let i = g * 8;
        let word = u64::from_le_bytes(self.data[i..i + 8].try_into().unwrap());
        let shift = (j % GROUP) * 4;
        let prev = word & ((1u64 << shift) - 1);
        let mask = 0x0f0f0f0f0f0f0f0fu64;
        let sums = (prev & mask) + ((prev >> 4) & mask);
        let offset = sums.wrapping_mul(0x0101010101010101) >> 56;
        let k = ROWS / 2 + 2 * g;
        let start = u16::from_le_bytes([self.data[k], self.data[k + 1]]);
        (
            start as usize + offset as usize,
            ((word >> shift) & 15) as usize,
        )
    }
    fn get(&self, j: usize) -> u64 {
        if self.data.is_empty() {
            return 0;
        }
        let (start, n) = self.location(j);
        let mut v = [0; 8];
        v[..n].copy_from_slice(&self.data[start..start + n]);
        u64::from_le_bytes(v)
    }
    fn set(&mut self, j: usize, v: u64) {
        if self.data.is_empty() {
            if v == 0 {
                return;
            }
            self.data.resize(HEADER, 0);
            for off in self.data[ROWS / 2..].chunks_exact_mut(2) {
                off.copy_from_slice(&(HEADER as u16).to_le_bytes());
            }
        }
        let (start, old) = self.location(j);
        let new = width(v);
        if old != new {
            let len = self.data.len();
            if new > old {
                self.data.reserve_exact(32);
                self.data.resize(len + new - old, 0);
            }
            self.data.copy_within(start + old..len, start + new);
            self.data.truncate(len + new - old);
            let shift = (j % 2) * 4;
            self.data[j / 2] = (self.data[j / 2] & !(15 << shift)) | ((new as u8) << shift);
            for off in self.data[ROWS / 2 + 2 * (1 + j / GROUP)..HEADER].chunks_exact_mut(2) {
                let n = u16::from_le_bytes([off[0], off[1]]) as usize;
                off.copy_from_slice(&((n + new - old) as u16).to_le_bytes());
            }
        }
        self.data[start..start + new].copy_from_slice(&v.to_le_bytes()[..new]);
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
