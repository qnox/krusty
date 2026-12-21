//! Whether a serialized body can reach its end, as the missing-return check reads it.
//!
//! The checker reads a source block syntactically: a jump or `throw` diverges, a loop on the
//! constant `true` with no `break` of its own never ends, and an `if` with an `else` terminates
//! when every branch does, and a `try` terminates when its block and every `catch` do. A KLIB body may also come from a compiler plugin that ran after the
//! checker, such as atomicfu, which ends a valued body with a call of an inline function it
//! generated, typed `Unit`, whose body loops forever. kotlinc inlines that call before it emits
//! the body, and the expansion never ends; such a call terminates its body here too. A producer
//! that inlines before it serializes leaves that expansion in the body instead: the container of
//! the call's arguments, and the returnable block of the inlined body, terminate when their
//! statements do and no `return` leaves the returnable block.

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
    /// never completes, is a block, an inlined call's argument container or inlined body, or a
    /// returnable block no `return` leaves, whose statements terminate, or is an `if` with an
    /// `else` all of whose branches terminate.
    pub(super) fn terminates(&self, expression: KlibIrExprId) -> bool {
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
            }
            | KlibIrExprKind::InlinedFunctionBlock { statements, .. } => {
                self.statements_terminate(statements)
            }
            KlibIrExprKind::Block {
                statements,
                origin: Some(origin),
            } if origin == "INLINE_ARGS_CONTAINER" => self.statements_terminate(statements),
            // A `return` naming the block ends the block, not the function.
            KlibIrExprKind::ReturnableBlock {
                symbol, statements, ..
            } => {
                self.statements_terminate(statements)
                    && self.returns_before_termination(statements, symbol) == 0
            }
            KlibIrExprKind::When {
                branches,
                origin: Some(origin),
            } if origin == "IF" => {
                has_else(self.arena, branches)
                    && branches.iter().all(|branch| self.terminates(branch.result))
            }
            // A `try` leaves the function on every path when its block and every `catch` do, or
            // when its `finally` does.
            KlibIrExprKind::Try {
                result,
                catches,
                finally,
            } => {
                (self.terminates(*result)
                    && catches
                        .iter()
                        .all(|handler| self.terminates(handler.result)))
                    || finally.is_some_and(|finally| self.terminates(finally))
            }
            KlibIrExprKind::Call {
                access,
                super_qualifier: None,
            } => self.calls.inline_never_completes(&access.symbol),
            _ => false,
        }
    }

    /// How many `return`s naming `target` the statements can reach before the first one that
    /// leaves the function. kotlinc ends an inlined body with a `return` to its block, which is
    /// unreachable after a loop that never ends.
    fn returns_before_termination(
        &self,
        statements: &[KlibIrStatement],
        target: &KlibIrSymbol,
    ) -> usize {
        let mut count = 0;
        for statement in statements {
            let KlibIrStatement::Expression(expression) = statement else {
                count += self
                    .arena
                    .returns_to(std::slice::from_ref(statement), target);
                continue;
            };
            if !self.terminates(*expression) {
                count += self
                    .arena
                    .returns_to(std::slice::from_ref(statement), target);
                continue;
            }
            count += match &self.arena.expr(*expression).kind {
                KlibIrExprKind::Block { statements, .. }
                | KlibIrExprKind::InlinedFunctionBlock { statements, .. }
                | KlibIrExprKind::ReturnableBlock { statements, .. } => {
                    self.returns_before_termination(statements, target)
                }
                _ => self
                    .arena
                    .returns_to(std::slice::from_ref(statement), target),
            };
            return count;
        }
        count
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

/// Whether the serialized body of `function` never completes: each expansion of it, as kotlinc
/// inlines it, leaves its caller or never ends, rather than reaching its end or returning.
pub(in super::super) fn never_completes(
    arena: &KlibIrArena,
    function: &KlibIrFunction,
    calls: &dyn InlineCompletion,
) -> bool {
    let Some(KlibIrBody::Block(statements)) = &function.body else {
        return false;
    };
    let termination = Termination {
        arena,
        breakable_loops: &arena.broken_loops(function),
        calls,
    };
    // A `return` naming the function ends its expansion and continues the caller: only one the
    // body never reaches before it leaves its caller or loops forever keeps that true.
    termination.statements_terminate(statements)
        && termination.returns_before_termination(statements, &function.base.symbol) == 0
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
