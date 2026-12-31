//! One bit per chunk, stored as-is in `cache_entries.chunk_bits`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    bits: Vec<u8>,
    len: u64,
}

impl Bitmap {
    pub fn new(len: u64) -> Self {
        Self {
            bits: vec![0; byte_len(len)],
            len,
        }
    }

    /// Every chunk set (the unused bits of the last byte stay clear).
    pub fn full(len: u64) -> Self {
        let mut bitmap = Self::new(len);
        for index in 0..len {
            bitmap.set(index);
        }
        bitmap
    }

    /// `None` when `bytes` does not have the size `len` bits need.
    pub fn from_bytes(len: u64, bytes: Vec<u8>) -> Option<Self> {
        (bytes.len() == byte_len(len)).then_some(Self { bits: bytes, len })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, index: u64) -> bool {
        index < self.len && self.bits[slot(index)] & mask(index) != 0
    }

    pub fn set(&mut self, index: u64) {
        if index < self.len {
            self.bits[slot(index)] |= mask(index);
        }
    }

    pub fn count(&self) -> u64 {
        self.bits
            .iter()
            .map(|byte| u64::from(byte.count_ones()))
            .sum()
    }

    pub fn is_full(&self) -> bool {
        self.count() == self.len
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bits
    }
}

fn byte_len(len: u64) -> usize {
    usize::try_from(len.div_ceil(8)).unwrap_or(usize::MAX)
}

fn slot(index: u64) -> usize {
    usize::try_from(index / 8).unwrap_or(usize::MAX)
}

fn mask(index: u64) -> u8 {
    1 << (index % 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_get_count() {
        let mut bits = Bitmap::new(10);
        assert_eq!(bits.as_bytes().len(), 2);
        assert!(!bits.get(3));
        bits.set(3);
        bits.set(9);
        bits.set(10); // out of range: ignored
        assert!(bits.get(3) && bits.get(9) && !bits.get(10));
        assert_eq!(bits.count(), 2);
        assert!(!bits.is_full());
        for i in 0..10 {
            bits.set(i);
        }
        assert!(bits.is_full());
        assert_eq!(Bitmap::full(10), bits);
        let copy = Bitmap::from_bytes(10, bits.as_bytes().to_vec()).unwrap();
        assert_eq!(copy, bits);
        assert!(Bitmap::from_bytes(10, vec![0]).is_none());
        assert!(Bitmap::new(0).is_full());
    }
}
