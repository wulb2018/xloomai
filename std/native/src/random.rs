//! 系统给的随机数（std.random）。
use std::hash::{BuildHasher, Hasher, RandomState};

/// 随机的 64 位。`RandomState` 是标准库给散列表防撞用的，种子来自系统，每次新建都不一样。
pub fn random_system_seed() -> i64 {
    RandomState::new().build_hasher().finish() as i64
}

#[cfg(test)]
mod tests {
    #[test]
    fn seeds_differ() {
        let seeds: std::collections::HashSet<i64> =
            (0..1000).map(|_| super::random_system_seed()).collect();
        assert_eq!(seeds.len(), 1000);
    }
}
