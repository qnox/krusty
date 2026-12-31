//! How much the process-wide KLIB caches may keep resident.
//!
//! The caches hold decoded declarations and trees, whose size follows the archive they came from.
//! An entry's weight is the archive's frozen channel bytes scaled by the measured expansion of
//! decoding them (about 25 MB retained for the 7 MB of channels in a platform stdlib), so a budget
//! bounds the memory a long-lived process spends on libraries however many it opens. Each of the
//! four caches (input-set builds, loaded archives, ordinary trees, prepared-inline trees) has its own
//! budget.
//!
//! A project whose modules open more input sets than the budget holds rebuilds the least recently
//! used ones on every pass; `KRUSTY_KLIB_CACHE_MB` raises the budget for a daemon that has the
//! memory.

use std::sync::OnceLock;

/// Bytes retained per frozen channel byte once an archive is decoded, rounded up.
const EXPANSION: usize = 4;

/// The default budget of each cache, in MiB: a few platform stdlibs and the dependencies of the
/// compilations in flight.
const DEFAULT_BUDGET_MB: usize = 256;

/// What each cache keeps resident, in estimated bytes.
pub(super) fn cache_budget() -> usize {
    static BUDGET: OnceLock<usize> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let megabytes = std::env::var("KRUSTY_KLIB_CACHE_MB")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(DEFAULT_BUDGET_MB);
        megabytes.saturating_mul(1 << 20)
    })
}

/// The estimated bytes a decode of `semantic_bytes` of archive channels keeps resident.
pub(super) fn retained_bytes(semantic_bytes: usize) -> usize {
    semantic_bytes.saturating_mul(EXPANSION)
}
