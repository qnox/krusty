//! Content identity and publication records for the compiler's local and downloaded artifacts.
//! Storage and compilation policy remain the consumers' responsibility.

// The native array-lane digest kernel opts out of coverage instrumentation.
#![cfg_attr(coverage_nightly, feature(coverage_attribute))]

pub mod digest;
mod key;
pub mod manifest;

pub use key::{ArtifactKeyInputs, CacheKey};
