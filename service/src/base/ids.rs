use std::hash::{BuildHasher, RandomState};

/// 128 bits from two independently keyed std hashers; no RNG crate needed.
pub(crate) fn token() -> String {
    let a = RandomState::new().hash_one(std::process::id());
    let b = RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{a:016x}{b:016x}")
}

pub(crate) fn uuid_v4() -> String {
    let s = token(); // 32 hex chars
    format!("{}-{}-4{}-a{}-{}", &s[0..8], &s[8..12], &s[13..16], &s[17..20], &s[20..32])
}
