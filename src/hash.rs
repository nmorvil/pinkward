//! FNV-1a, the hash of every fingerprint kept in the database (model and metric signatures, ratings)
//! and of the collection state. `std`'s hasher may change from one Rust release to the next, and a
//! changed hash would rebuild every model and rewrite every table once.

use std::hash::{Hash, Hasher};

const OFFSET: u64 = 0xcbf29ce484222325;
const PRIME: u64 = 0x100000001b3;

fn step(h: u64, b: u8) -> u64 {
    (h ^ b as u64).wrapping_mul(PRIME)
}

/// FNV-1a of these bytes.
pub fn bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(OFFSET, |h, &b| step(h, b))
}

struct Fnv(u64);

impl Hasher for Fnv {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |h, &b| step(h, b));
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// FNV-1a over the bytes `Hash` writes: the same in every build.
pub fn hash_of<T: Hash>(v: T) -> u64 {
    let mut h = Fnv(OFFSET);
    v.hash(&mut h);
    h.finish()
}

/// `hash_of`, as the 16 hex digits the state keeps.
pub fn hex<T: Hash>(v: T) -> String {
    format!("{:016x}", hash_of(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_1a_vectors() {
        assert_eq!(bytes(b""), 0xcbf29ce484222325);
        assert_eq!(bytes(b"a"), 0xaf63dc4c8601ec8c);
        assert_eq!(hash_of("a"), bytes(b"a\xff"));
        assert_eq!(hex("a"), format!("{:016x}", hash_of("a")));
    }
}
