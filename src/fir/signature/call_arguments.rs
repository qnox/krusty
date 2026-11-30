//! Compact call-argument facts shared by signature extraction, evaluation, and selection.

use super::ResolvedTy;
use crate::fir::{DeclarationId, OriginId, SigExprId, SigNameId};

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
    /// This provisional argument is itself a call whose generic result can be rebound by the
    /// enclosing callable's selected parameter. It is set only while probing the compact graph;
    /// materialization immediately re-evaluates the call with that expectation.
    pub contextual_call: bool,
    /// The provisional call is hidden by a nullability wrapper, so even an unqualified enclosing
    /// call must request its selected parameter before the wrapped call can be materialized.
    pub wrapped_contextual_call: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SigCallArgumentProbe<'a> {
    Typed(ResolvedSigCallArgument<'a>),
    PostponedLambda {
        parameter_count: u32,
        implicit_it: bool,
        name: Option<&'a str>,
        spread: bool,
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

    /// Whether this argument is already typed rather than a postponed literal or reference.
    pub fn is_typed(&self) -> bool {
        matches!(self, SigCallArgumentProbe::Typed(_))
    }

    /// A callable reference has a natural type, so a call whose candidates disagree on its
    /// function type leaves it unshaped and selection picks the overload accepting it, as does an
    /// argument that is already typed outside a contextual call. A lambda has no natural type, and
    /// a contextual call keeps its probe's defaulted formals, so either still needs a shape.
    pub fn unshaped(arguments: &[Self]) -> Option<Box<[Option<ResolvedTy>]>> {
        let needs_shape = |argument: &Self| match argument {
            Self::PostponedLambda { .. } => true,
            Self::Typed(argument) => argument.contextual_call,
            Self::PostponedCallableReference { .. } => false,
        };
        (!arguments.iter().any(needs_shape)).then(|| vec![None; arguments.len()].into_boxed_slice())
    }
}
