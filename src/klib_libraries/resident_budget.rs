//! How much the process-wide KLIB caches may keep resident.
//!
//! The caches hold decoded declarations and trees, whose size follows the archive they came from.
//! An entry's weight is the archive's frozen channel bytes scaled by the measured expansion of
//! decoding them (about 25 MB retained for the 7 MB of channels in a platform stdlib), so a budget
//! bounds the memory a long-lived process spends on libraries however many it opens.

/// Bytes retained per frozen channel byte once an archive is decoded, rounded up.
const EXPANSION: usize = 4;

/// What one cache keeps resident, in estimated bytes: a few platform stdlibs and the dependencies
/// of the compilations in flight.
pub(super) const CACHE_BUDGET: usize = 256 << 20;

/// The estimated bytes a decode of `frozen_bytes` of archive channels keeps resident.
pub(super) fn retained_bytes(frozen_bytes: usize) -> usize {
    frozen_bytes.saturating_mul(EXPANSION)
}
