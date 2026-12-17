//! Compact call-argument facts shared by signature extraction, evaluation, and selection.

use super::ResolvedTy;
use crate::fir::{DeclarationId, OriginId, SigExprId, SigNameId};
use crate::integer_constant::IntegerConstant;
use crate::types::TyParamName;

/// Integer-literal lower bounds that an enclosing call's sibling arguments impose on its open
/// formal type parameters while selecting a postponed callable reference.
///
/// In `choose(1, ::pick)` where `choose<T>(x: T, f: (T) -> String)` has not fixed `T` yet, the
/// sibling argument `1` still constrains any candidate parameter mapped against `T` to accept that
/// constant magnitude (so `pick(b: Byte)` is admitted and `200` is rejected for `Byte`).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IntegerLiteralBounds {
    bounds: Vec<(TyParamName, Vec<IntegerConstant>)>,
}

static EMPTY_INTEGER_LITERAL_BOUNDS: IntegerLiteralBounds =
    IntegerLiteralBounds { bounds: Vec::new() };

impl IntegerLiteralBounds {
    pub const EMPTY: Self = Self { bounds: Vec::new() };

    pub fn empty() -> &'static Self {
        &EMPTY_INTEGER_LITERAL_BOUNDS
    }

    pub fn new(bounds: Vec<(TyParamName, Vec<IntegerConstant>)>) -> Self {
        Self { bounds }
    }

    pub fn is_empty(&self) -> bool {
        self.bounds.is_empty()
    }

    pub fn constants_for(&self, formal: &TyParamName) -> Option<&[IntegerConstant]> {
        self.bounds
            .iter()
            .find(|(name, _)| name == formal)
            .map(|(_, constants)| constants.as_slice())
    }
}

/// The expectation an enclosing call supplies for one argument slot. Besides its functional/value
/// type, a callable reference also receives any integer-literal lower bounds constraining the
/// enclosing call's unbound type parameters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CallArgumentExpectation {
    pub ty: ResolvedTy,
    pub integer_literal_bounds: IntegerLiteralBounds,
}

impl CallArgumentExpectation {
    pub fn plain(ty: ResolvedTy) -> Self {
        Self {
            ty,
            integer_literal_bounds: IntegerLiteralBounds::EMPTY,
        }
    }

    pub fn with_integer_literal_bounds(
        ty: ResolvedTy,
        integer_literal_bounds: IntegerLiteralBounds,
    ) -> Self {
        Self {
            ty,
            integer_literal_bounds,
        }
    }
}

/// A contextual function literal written as a call argument: the declaration whose body holds it,
/// and the argument's own source origin, which identifies this literal among that body's others.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContextualFunctionSite {
    pub declaration: DeclarationId,
    pub argument: OriginId,
}

/// Source call facts needed by ordinary argument mapping and overload selection. The spelling is
/// temporary lookup input interned in the signature graph; no parser expression id survives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SigCallArgument {
    pub value: SigExprId,
    /// Exact source span of the written argument. This stays inside the temporary signature graph
    /// and lets Pass 1 attach applicability diagnostics to the same source location as Pass 2.
    pub origin: OriginId,
    pub name: Option<SigNameId>,
    pub spread: bool,
    /// Whether this argument is a lambda literal. Overload resolution applies lambda-specific rules
    /// to one, most visibly coercion of its result to an expected `Unit`.
    pub lambda: bool,
    /// Whether this argument was written as a trailing lambda outside the call's parentheses. It
    /// fills the last value parameter, past any defaulted parameters before it.
    pub trailing_lambda: bool,
}

/// A call argument after its compact expression has been evaluated. Names borrow the temporary
/// graph and disappear with it after signature finalization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResolvedSigCallArgument<'a> {
    pub ty: ResolvedTy,
    pub origin: OriginId,
    pub name: Option<&'a str>,
    pub spread: bool,
    pub integer_literal: Option<crate::integer_constant::IntegerConstant>,
    pub lambda: bool,
    pub trailing_lambda: bool,
    /// This provisional argument is itself a call whose generic result can be rebound by the
    /// enclosing callable's selected parameter. It is set only while probing the compact graph;
    /// materialization immediately re-evaluates the call with that expectation.
    pub contextual_call: bool,
    /// The provisional call is hidden by a nullability wrapper, so even an unqualified enclosing
    /// call must request its selected parameter before the wrapped call can be materialized.
    pub wrapped_contextual_call: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SigCallArgumentProbe<'a> {
    Typed(ResolvedSigCallArgument<'a>),
    PostponedLambda {
        parameter_types: Box<[Option<ResolvedTy>]>,
        implicit_it: bool,
        name: Option<&'a str>,
        spread: bool,
        trailing_lambda: bool,
    },
    PostponedCallableReference {
        name: Option<&'a str>,
        spread: bool,
    },
}

impl<'a> SigCallArgumentProbe<'a> {
    /// The parameter name this argument is written against (`name = value`), if any.
    pub fn name(&self) -> Option<&'a str> {
        match self {
            SigCallArgumentProbe::Typed(argument) => argument.name,
            SigCallArgumentProbe::PostponedLambda { name, .. }
            | SigCallArgumentProbe::PostponedCallableReference { name, .. } => *name,
        }
    }

    /// The expectation the selected parameter `expected` gives this argument: a nested generic call
    /// takes its result, a postponed lambda or reference its function shape, and a typed argument
    /// only when the call refreshes typed arguments.
    pub fn call_argument_expectation(
        &self,
        expected: crate::types::Ty,
        integer_literal_bounds: &IntegerLiteralBounds,
        refresh_typed_postponed: bool,
    ) -> Option<CallArgumentExpectation> {
        let contextual_call = matches!(self, Self::Typed(argument) if argument.contextual_call);
        let postponed_reference = matches!(self, Self::PostponedCallableReference { .. });
        let postponed_callable =
            postponed_reference || matches!(self, Self::PostponedLambda { .. });
        if !contextual_call && !postponed_callable && !(refresh_typed_postponed && self.is_typed())
        {
            return None;
        }
        let ty = (contextual_call || expected.non_null().is_fun())
            .then(|| ResolvedTy::new(expected).ok())
            .flatten()?;
        Some(
            if postponed_reference && !integer_literal_bounds.is_empty() {
                CallArgumentExpectation::with_integer_literal_bounds(
                    ty,
                    integer_literal_bounds.clone(),
                )
            } else {
                CallArgumentExpectation::plain(ty)
            },
        )
    }

    /// Whether this argument was written as a trailing lambda.
    pub fn trailing_lambda(&self) -> bool {
        match self {
            SigCallArgumentProbe::Typed(argument) => argument.trailing_lambda,
            SigCallArgumentProbe::PostponedLambda {
                trailing_lambda, ..
            } => *trailing_lambda,
            SigCallArgumentProbe::PostponedCallableReference { .. } => false,
        }
    }

    /// Whether this argument is already typed rather than a postponed literal or reference.
    pub fn is_typed(&self) -> bool {
        matches!(self, SigCallArgumentProbe::Typed(_))
    }

    /// The postponed lambda's explicit value-parameter types (with unannotated parameters as
    /// `Ty::Error`), or `None` when the lambda uses an implicit `it` parameter or this probe is
    /// not a postponed lambda.
    pub fn postponed_lambda_parameter_types(&self) -> Option<Vec<crate::types::Ty>> {
        let Self::PostponedLambda {
            parameter_types,
            implicit_it,
            ..
        } = self
        else {
            return None;
        };
        (!*implicit_it).then(|| {
            parameter_types
                .iter()
                .map(|ty| ty.map_or(crate::types::Ty::Error, ResolvedTy::get))
                .collect()
        })
    }

    /// A callable reference has a natural type, so a call whose candidates disagree on its
    /// function type leaves it unshaped and selection picks the overload accepting it, and the
    /// arguments beside it (`flatMapTo(LinkedHashSet(), Bar::list)`) stay as typed as the call left
    /// them. A lambda has no natural type and still needs a shape: `failure` reports its call.
    pub fn unshaped<E>(
        arguments: &[Self],
        failure: impl FnOnce() -> E,
    ) -> Result<Box<[Option<CallArgumentExpectation>]>, E> {
        let lambda = |argument: &Self| matches!(argument, Self::PostponedLambda { .. });
        match arguments.iter().any(lambda) {
            true => Err(failure()),
            false => Ok(SigCallArgumentExpectation::empty(arguments.len())),
        }
    }
}

/// Contextual shape and execution framing supplied to a postponed or nested call argument.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SigCallArgumentExpectation {
    pub ty: Option<ResolvedTy>,
    /// Whether the selected parameter executes the argument eagerly in the caller's frame
    /// (an `inline` callable parameter that is neither `crossinline` nor `noinline`).
    pub inline_eager: bool,
}

impl SigCallArgumentExpectation {
    pub const fn new(ty: Option<ResolvedTy>, inline_eager: bool) -> Self {
        Self { ty, inline_eager }
    }

    pub const fn deferred(ty: Option<ResolvedTy>) -> Self {
        Self {
            ty,
            inline_eager: false,
        }
    }

    pub const fn inlined(ty: Option<ResolvedTy>) -> Self {
        Self {
            ty,
            inline_eager: true,
        }
    }

    pub fn empty(len: usize) -> Box<[Self]> {
        vec![Self::default(); len].into_boxed_slice()
    }
}
