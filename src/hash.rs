//! The hashes kept in the database. They must not change from one build to the next: a changed fingerprint rebuilds
//! every model and rewrites every table once (hours, and twice the disk, at a million games).
//!
//! - `hash_of` / `hex`: the fingerprints of models, metrics and ratings, over what `Hash` writes. SipHash-1-3 with
//!   zero keys, from the `siphasher` crate: the algorithm of std's `DefaultHasher` today, which std does not promise
//!   to keep, so the fingerprints written by earlier versions still match.
//! - `bytes`: FNV-1a of raw bytes, for the version of the SQL macros (`keys.rs`).

use siphasher::sip::SipHasher13;
use std::hash::{Hash, Hasher};

/// FNV-1a of these bytes.
pub fn bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

/// SipHash-1-3 (zero keys) of what `Hash` writes: the same in every build.
pub fn hash_of<T: Hash>(v: T) -> u64 {
    let mut h = SipHasher13::new();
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
    }

    #[test]
    fn fingerprints_written_by_earlier_versions_still_match() {
        // Earlier versions hashed with std's DefaultHasher: a database they filled must not be rebuilt.
        #[allow(deprecated)]
        let std = |v: &(&str, u32)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            v.hash(&mut h);
            h.finish()
        };
        let v = ("SELECT 1", 7u32);
        assert_eq!(hash_of(v), std(&v));
        assert_eq!(hex("pinkward"), "341ee00b117f046c");
    }
}
