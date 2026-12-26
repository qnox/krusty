//! Implicit conversions the checker selects, and where their nodes stand in the source.

use super::super::header::{FirExprId, FirPlatformNarrowingId, FirSamConversionId, OriginId};
use super::super::signature::ResolvedTy;
use super::{FirBody, FirExpr, FirExprKind};

/// A checked implicit conversion selected by the frontend. Lowering applies this decision and does
/// not decide assignability, boxing, coercion, or smart-cast eligibility again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FirConversionKind {
    NumericWidening {
        to: ResolvedTy,
    },
    NumericConversion {
        to: ResolvedTy,
    },
    /// A value converted between a `@kotlin.NumericClass` class and a builtin integer type. Unlike a
    /// [`Self::NumericConversion`] it is never folded: the class is a distinct type until a target
    /// realizes its actualization.
    NumericClassConversion {
        to: ResolvedTy,
    },
    NullabilityWidening {
        to: ResolvedTy,
    },
    SmartCast {
        to: ResolvedTy,
        same_erased_upper_bound: bool,
        /// The operand's type is already a subtype of `to` through the bounds its declaration
        /// lists, so the value is read as it is: kotlinc inserts no cast for an upcast.
        upcast: bool,
    },
    /// A type-parameter receiver whose member was selected through the bound `to` declaring it.
    /// The value is not converted (kotlinc writes no cast); `to` is only the class the member is
    /// dispatched through, which a backend realizes in its own representation.
    BoundView {
        to: ResolvedTy,
    },
    Sam(FirSamConversionId),
    /// A Java/platform value committed to Kotlin's non-null type. The checker records both the
    /// boundary and the source expression text used by Kotlin's failure; common lowering merely
    /// realizes the already-selected yields-or-throws operation.
    PlatformNarrowing {
        narrowing: FirPlatformNarrowingId,
        to: ResolvedTy,
    },
    /// A regular function value converted to a suspend and/or `Unit`-returning function type, both
    /// shapes selected by the frontend; `ordinal` is its source-order place in its innermost callable.
    /// With `keeps_null`, a `null` value stays `null` and only a present one is converted.
    FunctionValue {
        from: ResolvedTy,
        to: ResolvedTy,
        ordinal: u32,
        keeps_null: bool,
    },
    /// A `Nothing`-typed `NotNullAssertion` (directly, via an `Elvis` RHS chain, or at a lambda
    /// block root) whose value crosses into a proper non-null expected type `to`. The assertion
    /// keeps its checked `Nothing` type in FIR; lowering realizes it against `to`.
    BottomNotNullAssertion {
        to: ResolvedTy,
    },
    CoerceToUnit,
}

/// A selected conversion and what required it: a call argument, a lambda's result, an assignment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FirConversion {
    pub origin: OriginId,
    pub kind: FirConversionKind,
}

impl FirBody {
    /// Wrap the checked `value` in an implicit conversion to `target`.
    ///
    /// kotlinc builds an implicit cast, coercion, widening or SAM wrap at its operand's offsets:
    /// the conversion has no source extent of its own, so it takes the operand's origin. A block
    /// is no operand of its own either: kotlinc converts the statement that yields its value (a
    /// lambda's last expression is its return value), so the conversion takes that value's
    /// origin. What required the conversion (a call argument, a lambda's result, an assignment)
    /// stays on [`FirConversion::origin`].
    pub fn add_implicit_conversion(
        &mut self,
        value: FirExprId,
        target: ResolvedTy,
        conversion: FirConversion,
    ) -> FirExprId {
        let mut yielded = value;
        while let FirExprKind::Block {
            result: Some(result),
            ..
        } = self.expressions[yielded.raw() as usize].kind
        {
            yielded = result;
        }
        let origin = self.expressions[yielded.raw() as usize].origin;
        self.add_expr(FirExpr {
            origin,
            ty: target,
            kind: FirExprKind::ImplicitConversion { value, conversion },
        })
    }
}
