//! Deterministic RNG — an exact clone of the original game's `XorShiftRandom`
//! (`dk.logisoft.airattack.game.XorShiftRandom extends java.util.Random`).
//!
//! The original overrides every `java.util.Random` production method with an
//! xorshift generator, so this is *not* the 48-bit LCG: `nextInt(n)` etc. all
//! consume exactly one xorshift32 step (or one xorshift64 step for
//! `nextLong`/`nextDouble`). Every method below reproduces the decompiled
//! arithmetic bit-for-bit so recorded parity cases replay identically.
//!
//! The original seeds both streams with `System.nanoTime()` (non-deterministic).
//! [`crate::state::GameState`] owns two streams (one for the wave system, one
//! for everything else, mirroring the two static instances `buz.a` and `bvh.a`)
//! and derives both from a single caller-supplied seed.

/// Java `int`/`i32` xorshift state + Java `long`/`i64` state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRng {
    int_seed: i32,
    long_seed: i64,
}

impl GameRng {
    /// `XorShiftRandom(long j)`: zero seeds are rejected, exactly like the
    /// original (`throw new IllegalArgumentException("Seed zero not allowed")`).
    pub fn new(seed: i64) -> Self {
        assert!(seed != 0, "Seed zero not allowed");
        Self {
            int_seed: seed as i32,
            long_seed: seed,
        }
    }

    /// Convenience: derive two non-zero sub-seeds from one 64-bit seed.
    /// Used by `GameState::with_seed` for the (waves, world) stream pair.
    pub fn split(seed: i64) -> (i64, i64) {
        let mut s = seed | 1;
        // A tiny splitmix-style stir; only used to derive sub-seeds, never for
        // gameplay draws (those go through the xorshift methods below).
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15u64 as i64);
        let a = splitmix64(&mut s);
        let b = splitmix64(&mut s);
        let a = if a == 0 { 0x0B00_B1E5 } else { a };
        let b = if b == 0 { 0x0DD_BA11 } else { b };
        (a, b)
    }

    /// One xorshift32 step (`next(int)`, `nextInt()`, `nextInt(int)`,
    /// `nextFloat` and hence `nextBoolean` all use this state).
    /// Java's `>>> 7` is a *logical* shift — cast through u32.
    fn xorshift32(&mut self) -> i32 {
        let mut s = self.int_seed;
        s ^= s << 13;
        s ^= ((s as u32) >> 7) as i32;
        s ^= s << 17;
        self.int_seed = s;
        s
    }

    /// One xorshift64 step (`nextLong`/`nextDouble`). `>>> 35` logical.
    fn xorshift64(&mut self) -> i64 {
        let mut s = self.long_seed;
        s ^= s << 21;
        s ^= ((s as u64) >> 35) as i64;
        s ^= s << 4;
        self.long_seed = s;
        s
    }

    /// `java.util.Random.next(bits)` override: low `bits` of one xorshift step.
    #[allow(dead_code)]
    fn next_bits(&mut self, bits: u32) -> i32 {
        self.xorshift32() & ((1i32 << bits) - 1)
    }

    /// `nextInt()`: the raw (possibly negative) xorshift word.
    pub fn next_int(&mut self) -> i32 {
        self.xorshift32()
    }

    /// `nextInt(bound)` for `bound > 0`. Exact decompiled algorithm:
    /// non power-of-two bounds take `(word & 0x7FFF_FFFF) % bound`
    /// (uniformly-biased, like the original); power-of-two bounds use the
    /// XOR-folding loop over `highest_bit_pos(bound)`-wide chunks.
    pub fn next_int_bounded(&mut self, bound: i32) -> i32 {
        assert!(bound > 0, "n must be positive");
        let word = self.xorshift32();
        if bound.isolate_lowest_one() != bound {
            // not a power of two
            return (word & 0x7FFF_FFFF) % bound;
        }
        if bound == 1 {
            return 0;
        }
        // `i7` computed with the original's mask ladder.
        let mut step: u32 = 0;
        if bound & 0xFFFF_0000u32 as i32 != 0 {
            step += 16;
        }
        if bound & 0xFF00_FF00u32 as i32 != 0 {
            step += 8;
        }
        if bound & 0xF0F0_F0F0u32 as i32 != 0 {
            step += 4;
        }
        if bound & 0xCCCC_CCCCu32 as i32 != 0 {
            step += 2;
        }
        if bound & 0xAAAA_AAAAu32 as i32 != 0 {
            step += 1;
        }
        let mask = bound - 1;
        let mut folded: i32 = 0;
        let mut shifted = word;
        let mut bits_left: i32 = 32;
        while bits_left >= step as i32 {
            folded ^= shifted & mask;
            shifted = ((shifted as u32) >> step) as i32;
            bits_left -= step as i32;
        }
        folded
    }

    /// `nextBoolean()` is *not* overridden by the original, so it is
    /// `java.util.Random.nextBoolean() == next(1) != 0`: one xorshift step,
    /// result = low bit.
    pub fn next_bool(&mut self) -> bool {
        self.xorshift32() & 1 != 0
    }

    /// `nextFloat()`: `(word & 0x00FF_FFFF) / 2^24`.
    pub fn next_float(&mut self) -> f32 {
        let word = self.xorshift32();
        (word & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    /// `nextLong()`: raw xorshift64 word.
    pub fn next_long(&mut self) -> i64 {
        self.xorshift64()
    }

    /// `nextDouble()`: `(long & (2^53 - 1)) / 2^53`.
    pub fn next_double(&mut self) -> f64 {
        let word = self.xorshift64();
        (word & 0x001F_FFFF_FFFF_FFFF) as f64 / 9_007_199_254_740_992.0
    }

    /// `bvh.b(n)` — centered roll: `nextInt(n) - n/2` (Java truncating division).
    pub fn next_bounded_centered(&mut self, bound: i32) -> i32 {
        self.next_int_bounded(bound) - bound / 2
    }

    /// Current 32-bit state (for save/serialize and parity tooling).
    pub fn int_seed(&self) -> i32 {
        self.int_seed
    }

    /// Current 64-bit state (for save/serialize and parity tooling).
    pub fn long_seed(&self) -> i64 {
        self.long_seed
    }

    /// Restore a captured state.
    pub fn restore(int_seed: i32, long_seed: i64) -> Self {
        Self {
            int_seed,
            long_seed,
        }
    }
}

fn splitmix64(state: &mut i64) -> i64 {
    const GOLDEN: i64 = 0x9E37_79B9_7F4A_7C15u64 as i64;
    const MUL1: i64 = 0xBF58_476D_1CE4_E5B9u64 as i64;
    const MUL2: i64 = 0x94D0_49BB_1331_11EBu64 as i64;
    *state = state.wrapping_add(GOLDEN);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(MUL1);
    z = (z ^ (z >> 27)).wrapping_mul(MUL2);
    z ^ (z >> 31)
}

/// Scale helper `bzg.d()`: `max(1.0, canvas_height / 480)`.
pub fn scale_for_height(canvas_height: f32) -> f32 {
    (canvas_height / 480.0).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xorshift32_sequence_matches_java_reference() {
        // Reference from the decompiled algorithm with seed 1:
        // s ^= s<<13  -> 1 ^ 8192        = 8193
        // s ^= s>>>7  -> 8193 ^ 64       = 8257
        // s ^= s<<17  -> 8257 ^ 0x40820000 (truncated) = 0x40822041
        let mut r = GameRng::new(1);
        let a = r.next_int();
        assert_eq!(a, 0x4082_2041u32 as i32);
        // Second step recomputed from the same recurrence.
        let s1 = 0x4082_2041u32 as i32;
        let s2 = s1 ^ (s1 << 13);
        let s2 = s2 ^ ((s2 as u32) >> 7) as i32;
        let s2 = s2 ^ (s2 << 17);
        let b = r.next_int();
        assert_eq!(b, s2);
        assert_eq!(r.int_seed(), s2);
    }

    #[test]
    fn bounded_basic_range() {
        let mut r = GameRng::new(12345);
        for _ in 0..10_000 {
            let v = r.next_int_bounded(7);
            assert!((0..7).contains(&v));
        }
        let mut r = GameRng::new(999);
        for _ in 0..10_000 {
            let v = r.next_int_bounded(256); // power of two path
            assert!((0..256).contains(&v));
        }
    }

    #[test]
    fn float_range_and_bool() {
        let mut r = GameRng::new(777);
        for _ in 0..1000 {
            let f = r.next_float();
            assert!((0.0..1.0).contains(&f));
            let _ = r.next_bool();
        }
    }

    #[test]
    fn zero_seed_rejected() {
        assert!(std::panic::catch_unwind(|| GameRng::new(0)).is_err());
    }

    #[test]
    fn scale_matches_bzg() {
        assert_eq!(scale_for_height(480.0), 1.0);
        assert_eq!(scale_for_height(240.0), 1.0);
        assert_eq!(scale_for_height(960.0), 2.0);
    }
}
