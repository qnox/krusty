//! Checked facts about Kotlin's integral ranges and progressions that counted loops consume.

use crate::types::Ty;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirRangeOperation {
    Through,
    OpenEnd,
    Until,
    DownTo,
}

/// Provider-owned semantic reason a selected range declaration may be realized as comparisons.
/// This is distinct from [`FirRangeOperation`], which records only the source syntax: a custom
/// declaration can use the same syntax but must execute its returned range's `contains` operator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirRangeComparisonProvenance {
    RangeConstruction { open_end: bool },
    FloatingRangeMembership,
    RangeUntil,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirRangeCounterKind {
    Int,
    Long,
    Char,
    UInt,
    ULong,
}

impl FirRangeCounterKind {
    pub const fn ty(self) -> Ty {
        match self {
            Self::Int => Ty::Int,
            Self::Long => Ty::Long,
            Self::Char => Ty::Char,
            Self::UInt => Ty::UInt,
            Self::ULong => Ty::ULong,
        }
    }

    pub const fn of(ty: Ty) -> Option<Self> {
        Some(match ty {
            Ty::Int => Self::Int,
            Ty::Long => Self::Long,
            Ty::Char => Self::Char,
            Ty::UInt => Self::UInt,
            Ty::ULong => Self::ULong,
            _ => return None,
        })
    }
}

/// A progression value a counted loop iterates by reading its `first`, `last` and `step`
/// (kotlinc's `DefaultProgressionHandler`), with the members the resolver selected from the
/// progression class's declarations. A `*Range` has step 1 and always increases, so it has no
/// `step` read; any other progression's direction is known only at run time from its step's sign.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirProgressionClass {
    /// The progression's static type, whose members the loop reads.
    pub ty: Ty,
    pub counter: FirRangeCounterKind,
    pub first: super::FirPropertyTarget,
    pub last: super::FirPropertyTarget,
    pub step: Option<super::FirPropertyTarget>,
}

/// A stdlib function kotlinc's lowering calls on its own (a counted loop's
/// `getProgressionLastElement`, an exhaustive `when`'s `throwNoWhenBranchMatchedException`), as
/// resolution selected it from the provider's declarations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirRuntimeFunction {
    pub function: super::ExternalCallableId,
    pub parameters: Box<[Ty]>,
    pub result: Ty,
}

/// A stdlib constructor a counted loop calls on its own (the `IllegalArgumentException(String)` a
/// stepped loop throws with), as resolution selected it from the provider's declarations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FirRuntimeConstruction {
    pub classifier: crate::types::TypeName,
    pub constructor: super::ExternalCallableId,
    pub parameters: Box<[Ty]>,
}

/// Where a counted loop's progression comes from, as kotlinc's `HeaderInfoBuilder` handlers see
/// it. The checker builds this from the selected `kotlin.ranges` declarations; common lowering turns
/// it into the loop's first, last and step.
#[derive(Clone, Debug, PartialEq)]
pub enum FirProgressionSource {
    /// `start..end`, `start..<end`, `start until end` or `start downTo end`.
    Literal {
        operation: FirRangeOperation,
        start: super::FirExprId,
        end: super::FirExprId,
    },
    /// A progression value read through its `first`, `last` and `step`.
    ///
    /// `stepped` is the same progression when it is `start until end step step` with a constant
    /// end and step and a constant or local start: kotlinc builds `until … step` as a value, since
    /// `step` needs an inclusive last, but a target with no bytecode to match can count it with
    /// `end - 1` as that last instead. Its operands are re-read, never re-evaluated.
    Value {
        progression: Box<FirProgressionClass>,
        iterable: super::FirExprId,
        stepped: Option<Box<FirProgressionSource>>,
    },
    /// `nested step step`, moving `last` with the `getProgressionLastElement` overload resolution
    /// selected for the progression's class.
    Step {
        nested: Box<FirProgressionSource>,
        step: super::FirExprId,
        last_element: FirRuntimeFunction,
        /// The constructor of the exception a step that is not positive fails with.
        failure: FirRuntimeConstruction,
    },
    /// `nested.reversed()`.
    Reversed(Box<FirProgressionSource>),
    /// `receiver.indices`, counted from 0 until its size read once on the receiver.
    Indices(FirIndices),
}

/// `receiver.indices` of an array, a `Collection` or a `CharSequence` as kotlinc's
/// `IndicesHandler` sees it: the range from 0 until `size`, the member selected on the class the
/// `indices` declaration receives, read on the receiver. `view` is that class when the receiver's
/// own static class is another one, which kotlinc casts it to before the read.
#[derive(Clone, Debug, PartialEq)]
pub struct FirIndices {
    pub receiver: super::FirReceiver,
    pub view: Option<Ty>,
    pub size: super::FirPropertyTarget,
}

impl FirProgressionSource {
    /// Whether kotlinc can iterate this progression with an inclusive last bound, which `step` and
    /// `reversed` need (`revertToLastInclusive`): only `until` and `..<` have no inclusive form.
    pub fn has_inclusive_last(&self) -> bool {
        !matches!(
            self,
            Self::Literal {
                operation: FirRangeOperation::Until | FirRangeOperation::OpenEnd,
                ..
            }
        )
    }
}
