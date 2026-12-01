//! Whether a serialized body can reach its end, as the missing-return check reads it.
//!
//! The checker reads a source block syntactically: a jump or `throw` diverges, a loop on the
//! constant `true` with no `break` of its own never ends, and an `if` with an `else` terminates
//! when every branch does. A KLIB body may also come from a compiler plugin that ran after the
//! checker, such as atomicfu, which ends a valued body with a call of an inline function it
//! generated, typed `Unit`, whose body loops forever. kotlinc inlines that call before it emits
//! the body, and the expansion never ends; such a call terminates its body here too.

use crate::fx_hash::HashSet;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrBody, KlibIrBranch, KlibIrExprId, KlibIrExprKind, KlibIrFunction,
    KlibIrStatement, KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSymbol};

/// What decides that a call never returns: the inline functions it may expand.
pub(in super::super) trait InlineCompletion {
    /// Whether `callee` is an inline function whose every expansion leaves its caller or never
    /// ends.
    fn inline_never_completes(&self, _callee: &KlibIrSymbol) -> bool {
        false
    }
}

/// The inline completion of a linker that expands no dependency inline function.
pub(super) struct NoInlineExpansion;

impl InlineCompletion for NoInlineExpansion {}

/// The termination facts of one serialized body.
pub(super) struct Termination<'a> {
    pub(super) arena: &'a KlibIrArena,
    /// Loops whose bodies contain a `break` that names that loop.
    pub(super) breakable_loops: &'a HashSet<u32>,
    pub(super) calls: &'a dyn InlineCompletion,
}

impl Termination<'_> {
    /// Whether a block of `statements` leaves the function on every path: one of its statements
    /// does.
    pub(super) fn statements_terminate(&self, statements: &[KlibIrStatement]) -> bool {
        statements.iter().any(|statement| match statement {
            KlibIrStatement::Expression(expression) => self.terminates(*expression),
            _ => false,
        })
    }

    /// Whether the statement or value `expression` leaves the function on every path: it
    /// diverges, is a loop that never ends, is a call of an inline function whose expansion
    /// never completes, is a block whose statements terminate, or is an `if` with an `else` all
    /// of whose branches terminate.
    fn terminates(&self, expression: KlibIrExprId) -> bool {
        if diverges(self.arena, expression) || self.loops_forever(expression) {
            return true;
        }
        match &self.arena.expr(expression).kind {
            KlibIrExprKind::TypeOperator {
                operator: KlibIrTypeOperator::ImplicitCoercionToUnit,
                argument,
                ..
            } => self.terminates(*argument),
            KlibIrExprKind::Block {
                statements,
                origin: None,
            } => self.statements_terminate(statements),
            KlibIrExprKind::When {
                branches,
                origin: Some(origin),
            } if origin == "IF" => {
                has_else(self.arena, branches)
                    && branches.iter().all(|branch| self.terminates(branch.result))
            }
            KlibIrExprKind::Call {
                access,
                super_qualifier: None,
            } => self.calls.inline_never_completes(&access.symbol),
            _ => false,
        }
    }

    /// Whether `expression` is a loop whose condition is the constant `true` and whose body
    /// contains no `break` naming that loop.
    pub(super) fn loops_forever(&self, expression: KlibIrExprId) -> bool {
        let (KlibIrExprKind::While(serialized) | KlibIrExprKind::DoWhile(serialized)) =
            &self.arena.expr(expression).kind
        else {
            return false;
        };
        matches!(
            self.arena.expr(serialized.condition).kind,
            KlibIrExprKind::Const(KlibIrConstant::Boolean(true))
        ) && !self.breakable_loops.contains(&serialized.id)
    }
}

/// Whether the serialized body of `function` never reaches its end: each expansion of it, as
/// kotlinc inlines it, leaves its caller or never ends.
pub(in super::super) fn never_completes(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    calls: &dyn InlineCompletion,
) -> bool {
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return false;
    };
    Termination {
        arena,
        breakable_loops: &arena.broken_loops(function),
        calls,
    }
    .statements_terminate(statements)
}

/// The checker's syntactic divergence of a source expression: a jump or `throw`, a block ending
/// in one, an `if` with an `else` all of whose branches diverge, and a call with a diverging
/// argument. A subjectless `when` is not read as diverging.
pub(super) fn diverges(arena: &KlibIrArena, id: KlibIrExprId) -> bool {
    match &arena.expr(id).kind {
        KlibIrExprKind::Throw(_)
        | KlibIrExprKind::Return { .. }
        | KlibIrExprKind::Break { .. }
        | KlibIrExprKind::Continue { .. } => true,
        KlibIrExprKind::TypeOperator {
            operator: KlibIrTypeOperator::ImplicitCoercionToUnit,
            argument,
            ..
        } => diverges(arena, *argument),
        KlibIrExprKind::Block {
            statements,
            origin: None,
        } => match statements.last() {
            Some(KlibIrStatement::Expression(last)) => diverges(arena, *last),
            _ => false,
        },
        KlibIrExprKind::When {
            branches,
            origin: Some(origin),
        } if origin == "IF" => {
            has_else(arena, branches)
                && branches.iter().all(|branch| diverges(arena, branch.result))
        }
        KlibIrExprKind::Call { access, .. } => super::calls::arguments(access)
            .into_iter()
            .flatten()
            .any(|argument| diverges(arena, argument)),
        _ => false,
    }
}

/// Whether the last of `branches` is a KLIB `else`: a branch whose condition is the constant
/// `true`.
pub(super) fn has_else(arena: &KlibIrArena, branches: &[KlibIrBranch]) -> bool {
    branches.last().is_some_and(|branch| {
        matches!(
            arena.expr(branch.condition).kind,
            KlibIrExprKind::Const(KlibIrConstant::Boolean(true))
        )
    })
}
