//! What a loop that reads its elements by index (kotlinc's `IndexedGetIterationHandler`) indexes,
//! and through which declarations.

use super::{FirCallTarget, FirPropertyTarget};

/// The iterable of an indexed loop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FirBuiltinIterableKind {
    Array,
    String,
    /// An unsigned array value class (`UByteArray`, `UShortArray`, `UIntArray`, `ULongArray`),
    /// whose `size` is cached once before the loop and whose elements are read through `get`.
    UnsignedArray(Box<FirIndexedMembers>),
    /// Any other `CharSequence` (`CharSequenceIterationHandler`). Its length may change while the
    /// loop runs, so the loop reads it again before every iteration instead of caching it.
    CharSequence(Box<FirIndexedMembers>),
}

/// The `size`/`length` property and `get(Int)` of a receiver an indexed loop indexes directly
/// (`ArrayIterationHandler` for unsigned arrays, `CharSequenceIterationHandler` for `CharSequence`),
/// selected by resolution on the declaring class itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirIndexedMembers {
    pub size: FirPropertyTarget,
    pub get: FirCallTarget,
}
