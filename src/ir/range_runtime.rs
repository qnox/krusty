//! The stdlib declarations counted-loop and range-membership realization calls on its own,
//! selected once by the handoff.
//!
//! kotlinc's `RangeContainsLowering` orders two unsigned values through the inline
//! `UInt.compareTo`/`ULong.compareTo`, whose body is the stdlib's `uintCompare`/`ulongCompare`.
//! Over a range the `Comparable` `rangeTo` builds it calls `Comparable.compareTo` instead
//! (`ComparableRangeInfo`). Membership in a range value reads its `first` and `last` members.
//! Membership in an `indices` range reads the receiver's size as kotlinc's
//! `IndicesHandler` does: an array's own size, a `Collection`'s `size` or a `CharSequence`'s
//! `length`. The realization runs after checking and cannot select a dependency
//! declaration, so the handoff selects them through the compilation's symbol source and records
//! their identities here.

use super::IrRuntimeFunction;
use crate::types::Ty;

/// The orderings range realization calls, as resolution selected them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IrRangeRuntime {
    /// `kotlin.uintCompare(Int, Int): Int`.
    pub uint_compare: Option<IrRuntimeFunction>,
    /// `kotlin.ulongCompare(Long, Long): Int`.
    pub ulong_compare: Option<IrRuntimeFunction>,
    /// The member `kotlin.Comparable.compareTo(other: T): Int`.
    pub comparable_compare_to: Option<IrRuntimeFunction>,
    /// The member `kotlin.collections.Collection.size: Int`.
    pub collection_size: Option<IrRuntimeProperty>,
    /// The member `kotlin.CharSequence.length: Int`.
    pub char_sequence_length: Option<IrRuntimeProperty>,
    /// The member `size: Int` of each unsigned array class, a value class whose size is its own
    /// member rather than an array's intrinsic one.
    pub unsigned_array_sizes: Vec<(crate::types::TypeName, IrRuntimeProperty)>,
    /// The member `toUInt()`/`toULong()` of each unsigned class that widens to a wider one, which
    /// kotlinc's `RangeContainsLowering` converts a narrower operand with.
    pub unsigned_widenings: Vec<UnsignedWidening>,
    /// Each stdlib range class, which steps by one, with the members that read its bounds.
    pub range_bounds: Vec<(crate::types::TypeName, IrRangeBounds)>,
}

/// The `first` and `last` members of a range class, as resolution selected them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrRangeBounds {
    pub first: IrRuntimeProperty,
    pub last: IrRuntimeProperty,
}

/// An unsigned class's member conversion to a wider unsigned type, as resolution selected it.
#[derive(Clone, Debug, PartialEq)]
pub struct UnsignedWidening {
    pub from: Ty,
    pub to: Ty,
    pub function: IrRuntimeFunction,
}

/// A member property range realization reads on its own, as resolution selected it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IrRuntimeProperty {
    pub property: crate::fir::ExternalPropertyId,
    /// The property's declared type.
    pub ty: Ty,
}

impl IrRangeRuntime {
    /// The selected ordering of the unsigned `counter`, `None` for any other counter.
    pub fn unsigned_compare(&self, counter: Ty) -> Option<&IrRuntimeFunction> {
        match counter {
            Ty::UInt => self.uint_compare.as_ref(),
            Ty::ULong => self.ulong_compare.as_ref(),
            _ => None,
        }
    }

    /// The selected member that converts the unsigned `from` to the wider unsigned `to`.
    pub fn unsigned_widening(&self, from: Ty, to: Ty) -> Option<&IrRuntimeFunction> {
        self.unsigned_widenings
            .iter()
            .find(|widening| widening.from == from && widening.to == to)
            .map(|widening| &widening.function)
    }

    /// The member functions among the selections: the ones a target may run a builtin class's own
    /// override of.
    pub(crate) fn member_callables(
        &self,
    ) -> impl Iterator<Item = crate::fir::ExternalCallableId> + '_ {
        self.comparable_compare_to
            .iter()
            .chain(
                self.unsigned_widenings
                    .iter()
                    .map(|widening| &widening.function),
            )
            .map(|function| function.function)
    }

    /// The member properties among the selections.
    pub(crate) fn member_properties(
        &self,
    ) -> impl Iterator<Item = crate::fir::ExternalPropertyId> + '_ {
        self.collection_size
            .iter()
            .chain(&self.char_sequence_length)
            .chain(self.unsigned_array_sizes.iter().map(|(_, size)| size))
            .chain(
                self.range_bounds
                    .iter()
                    .flat_map(|(_, bounds)| [&bounds.first, &bounds.last]),
            )
            .map(|property| property.property)
    }

    /// The selected bound members of the range class `class`.
    pub fn range_bounds(&self, class: crate::types::TypeName) -> Option<IrRangeBounds> {
        self.range_bounds
            .iter()
            .find(|(declaring, _)| *declaring == class)
            .map(|(_, bounds)| *bounds)
    }

    /// The selected `size` of the unsigned array class `class`.
    pub fn unsigned_array_size(&self, class: crate::types::TypeName) -> Option<IrRuntimeProperty> {
        self.unsigned_array_sizes
            .iter()
            .find(|(declaring, _)| *declaring == class)
            .map(|(_, size)| *size)
    }
}
