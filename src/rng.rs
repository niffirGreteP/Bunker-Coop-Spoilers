//! The game's random numbers, as the engine (HPL3, built with MSVC) makes them.
//!
//! Everything here was checked against the game: `rand` is the MSVC C runtime's linear congruential
//! generator, and `rand_l` / `rand_f` are the engine's `cMath_RandRectl` / `cMath_RandRectf`
//! (disassembled from AmnesiaTheBunker.exe).

#[derive(Clone, Debug)]
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: i32) -> Self {
        Rng { state: seed as u32 }
    }

    /// `cMath_Randomize(seed)`: `srand(seed)`.
    pub fn srand(&mut self, seed: i32) {
        self.state = seed as u32;
    }

    /// MSVC `rand()`: 0..=32767.
    pub fn rand(&mut self) -> i32 {
        self.state = self.state.wrapping_mul(214013).wrapping_add(2531011);
        ((self.state >> 16) & 0x7fff) as i32
    }

    /// `cMath_RandRectl(min, max)`: `min + rand() % (max - min + 1)`.
    /// (The game divides by zero on an empty range; we return `min` instead.)
    pub fn rand_l(&mut self, min: i32, max: i32) -> i32 {
        let r = self.rand();
        let span = max.wrapping_sub(min).wrapping_add(1);
        if span == 0 {
            return min;
        }
        min.wrapping_add(r.wrapping_rem(span))
    }

    /// `cMath_RandRectf(min, max)`: `min + rand() * (1/32767) * (max - min)`, in single precision.
    pub fn rand_f(&mut self, min: f32, max: f32) -> f32 {
        let r = self.rand() as f32;
        let k = f32::from_bits(0x3800_0100); // 1/32767 as stored in the game
        (r * k) * (max - min) + min
    }
}

/// `cString_GetHash`: FNV-1a over the string's bytes taken from the last to the first.
pub fn string_hash(s: &str) -> u32 {
    if s.is_empty() {
        return 0;
    }
    let mut h: u32 = 0x811c_9dc5;
    for &b in s.as_bytes().iter().rev() {
        let c = b as i8 as i32 as u32; // the engine reads signed chars
        h = (h ^ c).wrapping_mul(0x0100_0193);
    }
    h
}

/// The seed the co-op mod gives the random generator for a randomizer stage
/// (`CoopWorld_SeedRandom`): world seed plus the stage name's hash, modulo 100000.
pub fn stage_seed(world_seed: i32, stage: &str) -> i32 {
    world_seed.wrapping_add((string_hash(stage) % 100_000) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_hashes_match_the_game_logs() {
        assert_eq!(stage_seed(31904, "setup"), 33510);
        assert_eq!(stage_seed(31904, "init"), 96155);
        assert_eq!(stage_seed(31904, "fuseboxes"), 66813);
        assert_eq!(stage_seed(711287021, "arena"), 711306333);
    }

    #[test]
    fn first_draws_are_the_logged_item_seeds() {
        let mut r = Rng::new(33510);
        let v: Vec<i32> = (0..7).map(|_| r.rand_l(0, 2_000_000_000)).collect();
        assert_eq!(v, [11164, 961, 11032, 9136, 13380, 227, 6054]);
    }
}
