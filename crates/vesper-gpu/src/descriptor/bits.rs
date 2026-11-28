//! Packed `u64` bitset of taken dynamic descriptor slots (16 KiB for 131,072
//! slots; fits in L1 cache and scans 64 occupied slots per cycle via
//! `trailing_ones()` / `trailing_zeros()`).

/// Compact bitmap tracking dynamic descriptor heap allocations.
pub(crate) struct DynamicBits {
    words: Vec<u64>,
    len: usize,
}

impl DynamicBits {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) fn get(&self, index: usize) -> Option<bool> {
        (index < self.len).then(|| (self.words[index / 64] & (1u64 << (index % 64))) != 0)
    }

    /// Index of the first set bit in `[start, end)`, or `None` if all are 0.
    pub(crate) fn first_taken(&self, start: usize, end: usize) -> Option<usize> {
        let end = end.min(self.len);
        let mut at = start;
        while at < end {
            let w = at / 64;
            let b = at % 64;
            let bits = (end - at).min(64 - b);
            let mask = if bits == 64 { !0u64 } else { ((1u64 << bits) - 1) << b };
            let hit = self.words[w] & mask;
            if hit != 0 {
                return Some(w * 64 + hit.trailing_zeros() as usize);
            }
            at += bits;
        }
        None
    }

    fn find_in(&self, start: usize, limit: usize, n: usize) -> Option<usize> {
        let limit = limit.min(self.len);
        let mut at = start;
        while at + n <= limit {
            let w = at / 64;
            let b = at % 64;
            let shifted = self.words[w] >> b;
            let ones = shifted.trailing_ones() as usize;
            if ones > 0 {
                at += ones.min(64 - b);
                continue;
            }
            match self.first_taken(at, at + n) {
                None => return Some(at),
                Some(hit) => at = hit + 1,
            }
        }
        None
    }

    /// Finds `n` contiguous free slots starting at or after `cursor`, wrapping around.
    pub(crate) fn find_run(&self, cursor: usize, n: usize) -> Option<usize> {
        if n == 0 || n > self.len {
            return None;
        }
        if cursor + n <= self.len && self.first_taken(cursor, cursor + n).is_none() {
            return Some(cursor);
        }
        if let Some(at) = self.find_in(cursor, self.len, n) {
            return Some(at);
        }
        let second_end = cursor.saturating_add(n.saturating_sub(1)).min(self.len);
        self.find_in(0, second_end, n)
    }

    pub(crate) fn set_taken(&mut self, first: usize, n: usize) {
        let end = (first + n).min(self.len);
        let mut at = first;
        while at < end {
            let w = at / 64;
            let b = at % 64;
            let bits = (end - at).min(64 - b);
            let mask = if bits == 64 { !0u64 } else { ((1u64 << bits) - 1) << b };
            self.words[w] |= mask;
            at += bits;
        }
    }

    pub(crate) fn clear_taken(&mut self, first: usize, n: usize) -> u32 {
        let end = (first + n).min(self.len);
        let mut at = first;
        let mut freed = 0u32;
        while at < end {
            let w = at / 64;
            let b = at % 64;
            let bits = (end - at).min(64 - b);
            let mask = if bits == 64 { !0u64 } else { ((1u64 << bits) - 1) << b };
            let prev = self.words[w];
            freed += (prev & mask).count_ones();
            self.words[w] = prev & !mask;
            at += bits;
        }
        freed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_bits_allocates_wraps_and_clears_across_word_boundaries() {
        let mut bits = DynamicBits::new(200);
        // Occupy [0..60) and [66..130), leaving a 6-bit hole at [60..66) crossing word boundary.
        bits.set_taken(0, 60);
        bits.set_taken(66, 64);

        // Request 8 slots from cursor=0: skips 60..66 hole, lands at 130.
        assert_eq!(bits.find_run(0, 8), Some(130));
        // Request 6 slots from cursor=0: fits across the 64-bit word boundary at 60.
        assert_eq!(bits.find_run(0, 6), Some(60));

        // Fill tail [130..200) except 4 slots [196..200), clear [2..12) at front, test wrap-around.
        bits.set_taken(130, 66);
        assert_eq!(bits.clear_taken(2, 10), 10);
        // Clear idempotence: clearing already-free bits returns 0 freed.
        assert_eq!(bits.clear_taken(2, 10), 0);

        // From cursor=150, asking for 8 must wrap to index 2.
        assert_eq!(bits.find_run(150, 8), Some(2));
        // A run that cannot fit anywhere returns None.
        assert_eq!(bits.find_run(0, 50), None);
    }
}
