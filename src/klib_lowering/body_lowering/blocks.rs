//! Blocks as checked FIR lowers source blocks.
//!
//! A source block keeps its last statement apart as the block's value when that statement is an
//! expression; a declaration, an assignment, a loop or a jump stays a statement. The block's
//! checked type is then its value's type, `Nothing` when it ends in a jump, and `Unit` otherwise.
//! A KLIB does not keep that distinction: it types a block by where it is used, and coerces each
//! statement of another type to `Unit`. This module rebuilds the source shape from the statement
//! forms, so a block lowers to the block checked FIR lowering produces for its source.

use super::{mismatch, unsupported, BodyLowering, CallLinker, Lowered, LoweredFunction};
use crate::ir::{ExprId, IrExpr, IrFile};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrBranch, KlibIrExprId, KlibIrExprKind, KlibIrStatement, KlibIrTypeOperator,
};
use crate::metadata::klib_ir::{KlibIrConstant, KlibIrSymbol};
use crate::types::Ty;

use super::super::decline::KlibBodyDeclineReason;
use super::super::function_lowering::FunctionHeader;
use super::super::ir_builtins::IrBuiltinOperators;
use super::super::same_library_class::LocalMemberFields;

impl BodyLowering<'_> {
    /// The function's body. Checked FIR lowering lowers a block body as the source block, typed
    /// by its checked type, inside the callable's own block; both are the callable's scope. A
    /// function whose result is not `Unit` must not reach the end of its body: the body is typed
    /// `Nothing`, or leaves the function on every path as the checker's missing-return check reads
    /// it ([`Self::statements_terminate`]). One that can reach its end declines.
    pub(in super::super) fn body(mut self, statements: &[KlibIrStatement]) -> Lowered<ExprId> {
        let source = self.block(statements)?;
        if self.header.result() != Ty::Unit
            && self.lowered_type(source) != Ty::Nothing
            && !self.statements_terminate(statements)
        {
            return Err(KlibBodyDeclineReason::MissingReturn);
        }
        let body = self.ir.add_expr(IrExpr::Block {
            stmts: vec![source],
            value: None,
        });
        self.ir.callable_scopes.insert(source);
        self.ir.callable_scopes.insert(body);
        Ok(body)
    }

    /// The body of a constructor template: the instance the constructor's delegation builds, then
    /// the constructor's own statements run on it, then the instance as the result. The instance
    /// is a local named by the class's own `this` symbol, which the statements read.
    pub(in super::super) fn constructor_template_body(
        mut self,
        this: &KlibIrSymbol,
        statements: &[KlibIrStatement],
    ) -> Lowered<ExprId> {
        let Some((KlibIrStatement::Expression(delegate), rest)) = statements.split_first() else {
            return Err(mismatch("a secondary constructor does not delegate"));
        };
        let KlibIrExprKind::DelegatingConstructorCall(access) = &self.arena.expr(*delegate).kind
        else {
            return Err(mismatch(
                "a secondary constructor does not delegate before its own statements",
            ));
        };
        let instance_type = self.header.result();
        let construction = self.constructor_call(access, 0, instance_type)?;
        let local = self.locals.temporary(this, instance_type, false)?;
        let instance = self.ir.add_expr(IrExpr::Variable {
            index: local.index,
            ty: instance_type,
            init: Some(construction),
            named: false,
        });
        let run = self.block_with_prefix(vec![instance], rest)?;
        let read = self.read(this)?;
        let returned = self.ir.add_expr(IrExpr::Return(Some(read)));
        self.ir.checked_return_depths.insert(returned, 0);
        let source = self.ir.add_expr(IrExpr::Block {
            stmts: vec![run, returned],
            value: None,
        });
        self.ir.set_logical_type(source, Ty::Nothing);
        let body = self.ir.add_expr(IrExpr::Block {
            stmts: vec![source],
            value: None,
        });
        self.ir.callable_scopes.insert(source);
        self.ir.callable_scopes.insert(body);
        Ok(body)
    }

    /// A parameter's default, lowered as checked FIR lowers the source default: a value of the
    /// parameter's declared type, which may read the parameters before it.
    ///
    /// A default of a proper subtype of the parameter's type, such as `joinToString`'s `", "` for
    /// its `CharSequence` separator, carries the coercion to the declared type that checked FIR
    /// lowering places on a source default.
    fn default_value(mut self, default: KlibIrExprId, declared: Ty) -> Lowered<ExprId> {
        let lowered = self.expression(default)?;
        let actual = self.lowered_type(lowered);
        if actual != declared && actual != Ty::Nothing && self.is_supertype_of(declared, actual) {
            let coerced = self.coercion(lowered, declared);
            return Ok(self.typed(coerced, declared));
        }
        self.declared_lowered(lowered, declared)
    }
}

/// Publish the serialized parameter defaults of `function`, each lowered in the function's own
/// frame, as checked FIR lowering publishes a source declaration's: one slot per parameter, and
/// only when the declaration has a default at all. A member of a file-local class reads its
/// class's `fields` in its defaults as in its body (`size: Int = this.available`).
pub(in super::super) fn publish_parameter_defaults(
    arena: &KlibIrArena,
    function: LoweredFunction<'_>,
    header: &FunctionHeader,
    builtins: &IrBuiltinOperators,
    ir: &mut IrFile,
    linker: &mut dyn CallLinker,
    fields: Option<&LocalMemberFields<'_>>,
) -> Lowered<()> {
    if let Some(defaults) =
        lower_parameter_defaults_reading(arena, function, header, builtins, ir, linker, fields)?
    {
        ir.fn_params
            .get_mut(&function.function)
            .expect("a declared function publishes its parameters")
            .defaults = Some(defaults);
    }
    Ok(())
}

/// The serialized parameter defaults of `function`, each lowered in the function's own frame,
/// one slot per parameter; none when the declaration declares no default at all.
pub(in super::super) fn lower_parameter_defaults(
    arena: &KlibIrArena,
    function: LoweredFunction<'_>,
    header: &FunctionHeader,
    builtins: &IrBuiltinOperators,
    ir: &mut IrFile,
    linker: &mut dyn CallLinker,
) -> Lowered<Option<Vec<Option<ExprId>>>> {
    lower_parameter_defaults_reading(arena, function, header, builtins, ir, linker, None)
}

fn lower_parameter_defaults_reading(
    arena: &KlibIrArena,
    function: LoweredFunction<'_>,
    header: &FunctionHeader,
    builtins: &IrBuiltinOperators,
    ir: &mut IrFile,
    linker: &mut dyn CallLinker,
    fields: Option<&LocalMemberFields<'_>>,
) -> Lowered<Option<Vec<Option<ExprId>>>> {
    if header.defaults().iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut defaults = Vec::with_capacity(header.params().len());
    for (default, &declared) in header.defaults().iter().zip(header.params()) {
        defaults.push(match *default {
            Some(default) => {
                let lowering = BodyLowering::new(arena, function, header, builtins, ir, linker);
                let lowering = match fields {
                    Some(fields) => lowering.reading_local_fields(fields),
                    None => lowering,
                };
                Some(lowering.default_value(default, declared)?)
            }
            None => None,
        });
    }
    Ok(Some(defaults))
}

impl BodyLowering<'_> {
    /// Whether a block of `statements` leaves the function on every path, as the checker's
    /// missing-return check reads a source block: one of its statements does.
    fn statements_terminate(&self, statements: &[KlibIrStatement]) -> bool {
        statements.iter().any(|statement| match statement {
            KlibIrStatement::Expression(expression) => self.terminates(*expression),
            _ => false,
        })
    }

    /// Whether the statement or value `expression` leaves the function on every path: it
    /// diverges, is a loop that never ends, is a block whose statements terminate, or is an `if`
    /// with an `else` all of whose branches terminate.
    fn terminates(&self, expression: KlibIrExprId) -> bool {
        if self.diverges(expression) || self.loops_forever(expression) {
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
                self.has_else(branches)
                    && branches.iter().all(|branch| self.terminates(branch.result))
            }
            _ => false,
        }
    }

    /// Whether `expression` is a loop whose condition is the constant `true` and whose lowered
    /// body contains no `break` naming that loop.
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

    /// A source block of `statements`, typed as checked FIR lowering types it.
    pub(super) fn block(&mut self, statements: &[KlibIrStatement]) -> Lowered<ExprId> {
        self.block_with_prefix(Vec::new(), statements)
    }

    /// A source block after bindings the enclosing form has already lowered, in the same scope.
    pub(super) fn block_with_prefix(
        &mut self,
        mut stmts: Vec<ExprId>,
        statements: &[KlibIrStatement],
    ) -> Lowered<ExprId> {
        if let Some((_, leading)) = statements.split_last() {
            // The checker erases what follows a jump, so a block that keeps it has no source.
            if leading
                .iter()
                .any(|statement| self.statement_diverges(statement))
            {
                return unsupported("a statement after a jump");
            }
        }
        let trailing = match statements.last() {
            Some(KlibIrStatement::Expression(last)) if self.is_source_expression(*last) => {
                Some(*last)
            }
            _ => None,
        };
        let leading = match trailing {
            Some(_) => &statements[..statements.len() - 1],
            None => statements,
        };
        // What an `if` that leaves the block proves holds for the rest of it.
        let mut guarded = Vec::new();
        for statement in leading {
            stmts.push(self.statement(statement)?);
            let proofs = self.exit_guard_proofs(statement);
            guarded.extend(self.enter_null_proofs(proofs));
        }
        let value = trailing.map(|trailing| self.discarded(trailing));
        self.leave_null_proofs(guarded);
        let value = value.transpose()?;
        let ty = match value {
            Some(value) => self.lowered_type(value),
            None if statements
                .last()
                .is_some_and(|statement| self.is_jump_statement(statement)) =>
            {
                Ty::Nothing
            }
            None => Ty::Unit,
        };
        let block = self.ir.add_expr(IrExpr::Block { stmts, value });
        Ok(self.typed(block, ty))
    }

    /// `id`, a statement form, in the place of an expression, as checked FIR lowering places a
    /// source statement there: inside a block of its own.
    pub(super) fn statement_block(&mut self, id: KlibIrExprId) -> Lowered<ExprId> {
        let jump = matches!(
            self.arena.expr(id).kind,
            KlibIrExprKind::Return { .. }
                | KlibIrExprKind::Break { .. }
                | KlibIrExprKind::Continue { .. }
        );
        let statement = self.expression(id)?;
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![statement],
            value: None,
        });
        Ok(self.typed(block, if jump { Ty::Nothing } else { Ty::Unit }))
    }

    /// Whether `id` is an expression of the source, rather than a statement (an assignment, a
    /// loop or a jump), and so a block's value when it ends one.
    pub(super) fn is_source_expression(&self, id: KlibIrExprId) -> bool {
        match &self.arena.expr(id).kind {
            KlibIrExprKind::Return { .. }
            | KlibIrExprKind::Break { .. }
            | KlibIrExprKind::Continue { .. }
            | KlibIrExprKind::SetValue { .. }
            | KlibIrExprKind::While(_)
            | KlibIrExprKind::DoWhile(_) => false,
            KlibIrExprKind::Block {
                origin: Some(origin),
                ..
            } => origin != "FOR_LOOP",
            _ => true,
        }
    }

    fn is_jump_statement(&self, statement: &KlibIrStatement) -> bool {
        matches!(
            statement,
            KlibIrStatement::Expression(id) if matches!(
                self.arena.expr(*id).kind,
                KlibIrExprKind::Return { .. }
                    | KlibIrExprKind::Break { .. }
                    | KlibIrExprKind::Continue { .. }
            )
        )
    }

    /// Whether the checker reads `statement` as always transferring control, which makes every
    /// later statement of its block unreachable.
    fn statement_diverges(&self, statement: &KlibIrStatement) -> bool {
        match statement {
            KlibIrStatement::Expression(id) => self.diverges(*id),
            _ => false,
        }
    }

    /// The checker's syntactic divergence of a source expression: a jump or `throw`, a block
    /// ending in one, an `if` with an `else` all of whose branches diverge, and a call with a
    /// diverging argument. A subjectless `when` is not read as diverging.
    pub(super) fn diverges(&self, id: KlibIrExprId) -> bool {
        match &self.arena.expr(id).kind {
            KlibIrExprKind::Throw(_)
            | KlibIrExprKind::Return { .. }
            | KlibIrExprKind::Break { .. }
            | KlibIrExprKind::Continue { .. } => true,
            KlibIrExprKind::TypeOperator {
                operator: KlibIrTypeOperator::ImplicitCoercionToUnit,
                argument,
                ..
            } => self.diverges(*argument),
            KlibIrExprKind::Block {
                statements,
                origin: None,
            } => match statements.last() {
                Some(KlibIrStatement::Expression(last)) => self.diverges(*last),
                _ => false,
            },
            KlibIrExprKind::When {
                branches,
                origin: Some(origin),
            } if origin == "IF" => {
                self.has_else(branches)
                    && branches.iter().all(|branch| self.diverges(branch.result))
            }
            KlibIrExprKind::Call { access, .. } => super::calls::arguments(access)
                .into_iter()
                .flatten()
                .any(|argument| self.diverges(argument)),
            _ => false,
        }
    }

    /// Whether the last of `branches` is a KLIB `else`: a branch whose condition is the constant
    /// `true`.
    pub(super) fn has_else(&self, branches: &[KlibIrBranch]) -> bool {
        branches.last().is_some_and(|branch| {
            matches!(
                self.arena.expr(branch.condition).kind,
                KlibIrExprKind::Const(KlibIrConstant::Boolean(true))
            )
        })
    }

    /// Whether checked FIR gives the `Unit` value `id` a `Unit` value of its own where a `Unit`
    /// result is required: a call, a subjectless `when`, an assignment and a block without a
    /// value do, an `if` and a read do not (the checker's `unit_effect_requires_value`).
    pub(super) fn unit_effect_requires_value(&self, id: KlibIrExprId) -> Lowered<bool> {
        Ok(match &self.arena.expr(id).kind {
            KlibIrExprKind::Call { .. } | KlibIrExprKind::SetValue { .. } => true,
            KlibIrExprKind::When { origin, .. } => origin.as_deref() == Some("WHEN"),
            KlibIrExprKind::Block {
                statements,
                origin: None,
            } => match statements.last() {
                Some(KlibIrStatement::Expression(last)) if self.is_source_expression(*last) => {
                    self.unit_effect_requires_value(self.coerced_value(*last))?
                }
                _ => true,
            },
            KlibIrExprKind::Return { .. }
            | KlibIrExprKind::Break { .. }
            | KlibIrExprKind::Continue { .. }
            | KlibIrExprKind::While(_)
            | KlibIrExprKind::DoWhile(_) => true,
            KlibIrExprKind::TypeOperator {
                operator: KlibIrTypeOperator::ImplicitCoercionToUnit,
                ..
            } => return Err(mismatch("a `Unit` value is coerced to `Unit`")),
            _ => false,
        })
    }

    /// The value a KLIB coerces to `Unit` at `id`, or `id` itself.
    pub(super) fn coerced_value(&self, id: KlibIrExprId) -> KlibIrExprId {
        match &self.arena.expr(id).kind {
            KlibIrExprKind::TypeOperator {
                operator: KlibIrTypeOperator::ImplicitCoercionToUnit,
                argument,
                ..
            } => *argument,
            _ => id,
        }
    }
}
