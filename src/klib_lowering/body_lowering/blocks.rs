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
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::Ty;

use super::super::class_initialization::ConstructorDelegation;
use super::super::decline::KlibBodyDeclineReason;
use super::super::function_lowering::FunctionHeader;
use super::super::ir_builtins::IrBuiltinOperators;
use super::super::same_library_class::LocalMemberFields;

/// The allocating constructor's source return target and its initialized instance.
#[derive(Clone)]
pub(super) struct ConstructedReturn {
    pub(super) target: KlibIrSymbol,
    pub(super) instance: KlibIrSymbol,
}

impl<'a> BodyLowering<'a> {
    /// The function's body. Checked FIR lowering lowers a block body as the source block, typed
    /// by its checked type, inside the callable's own block; both are the callable's scope. A
    /// function whose result is not `Unit` must not reach the end of its body: the body is typed
    /// `Nothing`, or leaves the function on every path as the checker's missing-return check reads
    /// it ([`Self::statements_terminate`]). One that can reach its end declines.
    pub(in super::super) fn body(mut self, statements: &'a [KlibIrStatement]) -> Lowered<ExprId> {
        self.capturing_nested_reads_of(statements);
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
        if self.exited_inherited_frame {
            // Run on its own, the exit it records has no frame to leave: only an expansion inside
            // that frame runs this body.
            self.ir.inline_only_fns.insert(self.function.function);
        }
        Ok(body)
    }

    /// The body of a constructor template: the instance the constructor's delegation builds, then
    /// the constructor's own statements run on it, then the instance as the result. The instance
    /// is a local named by the class's own `this` symbol, which the statements read. Any
    /// storage for that local becomes available only after the delegation.
    pub(in super::super) fn constructor_template_body(
        mut self,
        this: &KlibIrSymbol,
        statements: &[KlibIrStatement],
        with_instance_fields: impl FnOnce(Self, Ty) -> Self,
    ) -> Lowered<ExprId> {
        let ConstructorDelegation {
            prefix: temporaries,
            access,
            statements: rest,
        } = super::super::class_initialization::constructor_delegation(self.arena, statements)?;
        let mut prefix = Vec::new();
        for temporary in temporaries {
            prefix.push(self.statement(temporary)?);
        }
        let instance_type = self.header.result();
        let construction = self.constructor_call(access, 0, instance_type)?;
        let local = self.locals.temporary(this, instance_type, false)?;
        let instance = self.ir.add_expr(IrExpr::Variable {
            index: local.index,
            ty: instance_type,
            init: Some(construction),
            named: false,
        });
        prefix.push(instance);
        self = with_instance_fields(self, instance_type);
        self.constructed_return = Some(ConstructedReturn {
            target: self.function.symbol.clone(),
            instance: this.clone(),
        });
        let run = self.block_with_prefix(prefix, rest)?;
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

    /// The operand of an allocating constructor return. Its source operand is evaluated as
    /// Unit, and normal completion returns the initialized instance instead.
    pub(super) fn constructed_return_value(
        &mut self,
        target: &KlibIrSymbol,
        value: KlibIrExprId,
        expected: Ty,
    ) -> Lowered<Option<ExprId>> {
        let Some(instance) = self
            .constructed_return
            .as_ref()
            .filter(|constructed| &constructed.target == target)
            .map(|constructed| constructed.instance.clone())
        else {
            return Ok(None);
        };
        let effect = self.operand(value, Ty::Unit)?;
        let result = self.read(&instance)?;
        let result = self.typed(result, expected);
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: vec![effect],
            value: Some(result),
        });
        Ok(Some(self.typed(block, expected)))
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

/// The storage already authenticated for the member whose default is being evaluated.
pub(in super::super) enum DefaultMemberFields<'a, 's> {
    Local(&'a LocalMemberFields<'s>),
    Materialized(&'a super::super::body_unit::MemberClass<'s>),
}

/// Publish the serialized parameter defaults of `function`, each lowered in the function's own
/// frame, as checked FIR lowering publishes a source declaration's: one slot per parameter, and
/// only when the declaration has a default at all. A member reads its class's storage in its
/// defaults through the same authenticated receiver and layout as in its body.
pub(in super::super) fn publish_parameter_defaults(
    arena: &KlibIrArena,
    function: LoweredFunction<'_>,
    header: &FunctionHeader,
    builtins: &IrBuiltinOperators,
    ir: &mut IrFile,
    linker: &mut dyn CallLinker,
    fields: Option<DefaultMemberFields<'_, '_>>,
) -> Lowered<()> {
    if let Some(defaults) =
        lower_parameter_defaults_reading(arena, function, header, builtins, ir, linker, fields)?
    {
        ir.facts_mut(function.function)
            .params
            .as_mut()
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
    fields: Option<DefaultMemberFields<'_, '_>>,
) -> Lowered<Option<Vec<Option<ExprId>>>> {
    if header.defaults().iter().all(Option::is_none) {
        return Ok(None);
    }
    let mut defaults = Vec::with_capacity(header.params().len());
    for (default, &declared) in header.defaults().iter().zip(header.params()) {
        defaults.push(match *default {
            Some(default) => {
                let lowering = BodyLowering::new(arena, function, header, builtins, ir, linker)?;
                let lowering = match &fields {
                    Some(DefaultMemberFields::Local(fields)) => {
                        lowering.reading_local_fields(fields)
                    }
                    Some(DefaultMemberFields::Materialized(member)) => {
                        member.with_member_fields(lowering)
                    }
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
    /// The termination facts of the body being lowered: its loops broken as lowered, and the
    /// inline functions the linker reads.
    fn termination(&self) -> super::termination::Termination<'_> {
        super::termination::Termination {
            arena: self.arena,
            breakable_loops: &self.breakable_loops,
            calls: self.linker.inline_completion(),
        }
    }

    /// Whether a block of `statements` leaves the function on every path, as the checker's
    /// missing-return check reads a source block ([`super::termination`]).
    fn statements_terminate(&self, statements: &[KlibIrStatement]) -> bool {
        self.termination().statements_terminate(statements)
    }

    /// Whether `expression` is a loop whose condition is the constant `true` and whose lowered
    /// body contains no `break` naming that loop.
    pub(super) fn loops_forever(&self, expression: KlibIrExprId) -> bool {
        self.termination().loops_forever(expression)
    }

    /// Whether the statement or value `expression` leaves the function on every path.
    pub(super) fn terminates(&self, expression: KlibIrExprId) -> bool {
        self.termination().terminates(expression)
    }

    /// A source block of `statements`, typed as checked FIR lowering types it.
    pub(super) fn block(&mut self, statements: &[KlibIrStatement]) -> Lowered<ExprId> {
        self.block_with_prefix(Vec::new(), statements)
    }

    /// A source block whose serialized type is `ty`. A trailing read of a nullable value that a
    /// null proof in scope narrows to `ty` is the block's value at `ty`, as the smart cast
    /// checked FIR lowering places on it.
    pub(super) fn block_of_type(
        &mut self,
        statements: &[KlibIrStatement],
        ty: Ty,
    ) -> Lowered<ExprId> {
        self.block_with_prefix_of_type(Vec::new(), statements, Some(ty))
    }

    /// A source block after bindings the enclosing form has already lowered, in the same scope.
    pub(super) fn block_with_prefix(
        &mut self,
        stmts: Vec<ExprId>,
        statements: &[KlibIrStatement],
    ) -> Lowered<ExprId> {
        self.block_with_prefix_of_type(stmts, statements, None)
    }

    fn block_with_prefix_of_type(
        &mut self,
        mut stmts: Vec<ExprId>,
        statements: &[KlibIrStatement],
        serialized: Option<Ty>,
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
        // What an `if` that leaves the block proves holds for the rest of it. A proof of a local
        // the block stores to is out of scope where that store can happen, and stays out.
        let mut guarded = Vec::new();
        let mut suspended = Vec::new();
        let lowered = (|| {
            for statement in leading {
                if self.is_contract_declaration(statement) {
                    continue;
                }
                suspended.extend(self.suspend_written_proofs(statement));
                stmts.push(self.statement(statement)?);
                suspended.extend(self.end_written_proofs(statement));
                let mut proofs = self.exit_guard_proofs(statement);
                proofs.extend(self.stored_value_proofs(statement));
                guarded.extend(self.enter_null_proofs(proofs));
            }
            trailing
                .map(|trailing| -> Lowered<ExprId> {
                    let statement = KlibIrStatement::Expression(trailing);
                    suspended.extend(self.suspend_written_proofs(&statement));
                    let lowered = self.discarded(trailing)?;
                    let actual = self.lowered_type(lowered);
                    match serialized {
                        Some(expected) if actual.is_nullable() && !expected.is_nullable() => {
                            Ok(self
                                .null_proven_read(trailing, lowered, actual, expected)?
                                .unwrap_or(lowered))
                        }
                        _ => Ok(lowered),
                    }
                })
                .transpose()
        })();
        // Only a proof the block inherited comes back at its end: one the block entered itself
        // (an `if` that leaves, a stored non-null value) is gone with it, even when a later store
        // ended it first.
        suspended.retain(|proof| !guarded.contains(proof));
        self.leave_null_proofs(guarded);
        self.restore_proofs(suspended);
        let value = lowered?;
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

    /// Whether `statement` is a `contract { .. }` block. It describes the function to the
    /// compiler and does no work at run time, so kotlinc's backends remove it from a deserialized
    /// body before lowering; the call of its builder is never reached. The callee is the exact
    /// `kotlin.contracts.contract` declaration, joined by its public identity.
    fn is_contract_declaration(&self, statement: &KlibIrStatement) -> bool {
        let KlibIrStatement::Expression(id) = statement else {
            return false;
        };
        let KlibIrExprKind::Call {
            access,
            super_qualifier: None,
        } = &self.arena.expr(*id).kind
        else {
            return false;
        };
        access.symbol.kind == KlibIrSymbolKind::Function
            && matches!(
                &access.symbol.signature,
                KlibIrSignature::Public(callee)
                    if callee.package().segments() == ["kotlin", "contracts"]
                        && callee.declaration().segments() == ["contract"]
            )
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

    /// The checker's syntactic divergence of a source expression ([`super::termination::diverges`]).
    pub(super) fn diverges(&self, id: KlibIrExprId) -> bool {
        super::termination::diverges(self.arena, id)
    }

    /// Whether the last of `branches` is a KLIB `else`.
    pub(super) fn has_else(&self, branches: &[KlibIrBranch]) -> bool {
        super::termination::has_else(self.arena, branches)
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
