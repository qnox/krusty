//! What a loop that reads its elements by index (kotlinc's `IndexedGetIterationHandler`) indexes,
//! and through which declarations.

use super::{FirCallTarget, FirPropertyTarget};

/// The iterable of an indexed loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirBuiltinIterableKind {
    Array,
    String,
    /// Any other `CharSequence` (`CharSequenceIterationHandler`). Its length may change while the
    /// loop runs, so the loop reads it again before every iteration instead of caching it.
    CharSequence(Box<FirIndexedMembers>),
    /// An unsigned specialized array (`UByteArray`, `UShortArray`, `UIntArray`, `ULongArray`).
    /// Its `size` and element `get(Int)` are selected members of the unsigned array class rather
    /// than raw array intrinsics, with `size` cached once before the loop.
    UnsignedArray(Box<FirIndexedMembers>),
}

/// The size property and `get(Int)` an indexed loop reads: `length` and `get` of
/// `kotlin.CharSequence`, or `size` and `get` of an unsigned array class, each selected by
/// resolution on that indexed class itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirIndexedMembers {
    pub size: FirPropertyTarget,
    pub get: FirCallTarget,
}
