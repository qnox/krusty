use crate::fir::{
    FirExprId, FirExprKind, FirLocalClassCapture, FirLocalClassCaptureSource, FirStatementId,
    FirStatementKind, FirValueParameterName, LocalValueId, ResolvedTy,
};
use crate::ir::{ExprId, IrConst, IrCtorArg, IrDebugLocalProvenance, IrExpr, IrField};

use super::{BodyLowering, FirLoweringFailure, LoweringState};

impl BodyLowering<'_> {
    pub(super) fn root_statement_discarded(&self, index: usize) -> bool {
        let last_root = self.body.roots().len().saturating_sub(1);
        let last_root_discarded = !self.body.has_implicit_return()
            || self.body.result_type().map(crate::fir::ResolvedTy::get)
                == Some(crate::types::Ty::Unit);
        index < last_root || last_root_discarded
    }

    pub(super) fn discarded_expression(
        &mut self,
        expression: FirExprId,
    ) -> Result<ExprId, FirLoweringFailure> {
        let previous = self.discarded_expression.replace(expression);
        let result = self.expression(expression);
        self.discarded_expression = previous;
        result
    }

    pub(super) fn statement(
        &mut self,
        statement_id: FirStatementId,
        discarded: bool,
    ) -> Result<ExprId, FirLoweringFailure> {
        match self.statement_state(statement_id) {
            Some(LoweringState::Lowered(statement)) => return Ok(statement),
            Some(LoweringState::Computing) => {
                return Err(FirLoweringFailure::RecursiveStatement(statement_id));
            }
            Some(LoweringState::Uncomputed) => {}
            None => return Err(FirLoweringFailure::MissingStatement(statement_id)),
        }
        self.set_statement_state(statement_id, LoweringState::Computing);
        let statement = self
            .body
            .statement(statement_id)
            .ok_or(FirLoweringFailure::MissingStatement(statement_id))?;
        let origin = statement.origin;
        let first_generated = self.ir.exprs.len();
        let lowered = match &statement.kind {
            FirStatementKind::Local {
                target,
                ty,
                mutable,
                lateinit,
                deferred,
                initializer,
                conversion,
            } => {
                let init = initializer
                    .map(|initializer| self.expression_with_conversion(initializer, *conversion))
                    .transpose()?;
                if !*mutable && !*lateinit && !*deferred {
                    if let Some(empty) =
                        self.try_fold_constant_temporary(statement_id, *target, *ty, init)
                    {
                        return Ok(empty);
                    }
                }
                if let Some(initializer) = init {
                    self.ir.mark_early_inline_result_adaptation(initializer);
                }
                // A shared cell's holder is created uninitialized, as kotlinc's
                // `SharedVariablesLowering` does for a declaration without an initializer
                // (`lateinit` included): its `element` keeps the field's default.
                let init = if self.shared_local_type(*target).is_some() {
                    Some(self.shared_cell_new(*ty, init.filter(|_| !*deferred)))
                } else if *lateinit && init.is_none() {
                    Some(self.ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null)))
                } else {
                    init
                };
                let variable = self.ir.add_expr(IrExpr::Variable {
                    index: self.value_slot(*target),
                    ty: ty.get(),
                    init,
                    named: true,
                });
                if let Some(name) = self.body.debug_value_name(*target) {
                    self.ir.value_names.insert(variable, name.to_owned());
                }
                if *deferred {
                    self.ir.deferred_local_types.insert(variable, ty.get());
                }
                self.record_local_delegate_storage(*target, variable);
                variable
            }
            FirStatementKind::Expression(expression) => {
                if discarded {
                    self.discarded_expression(*expression)?
                } else {
                    self.expression(*expression)?
                }
            }
            FirStatementKind::Destructure {
                initializer,
                entries,
            } => {
                let parameter_destructuring = self.body.expr(*initializer).is_some_and(|expr| {
                    let FirExprKind::ValueRead(value) = expr.kind else {
                        return false;
                    };
                    self.body.parameters().iter().any(|parameter| {
                        parameter.value == value
                            && parameter.name == FirValueParameterName::Destructured
                    })
                });
                let initializer_value = self.expression(*initializer)?;
                // The container of a destructuring declaration is a compiler temporary. A read of
                // an immutable binding is its own snapshot, so each component call reads that
                // binding again instead (kotlinc drops the `<destruct>` temporary initialized from
                // one in `JvmOptimizationLowering`). Any other container is evaluated once here.
                let mut statements = Vec::new();
                let (container_slot, container_stable) =
                    if let Some(slot) = self.stable_value_read(initializer_value) {
                        (slot, true)
                    } else {
                        let temporary = self.allocate_temporary();
                        let initializer_ty = self
                            .body
                            .expr(*initializer)
                            .ok_or(FirLoweringFailure::MissingExpression(*initializer))?
                            .ty
                            .get();
                        let container = self.ir.add_expr(IrExpr::Variable {
                            index: temporary,
                            ty: initializer_ty,
                            init: Some(initializer_value),
                            named: false,
                        });
                        self.ir.destructuring_containers.insert(container);
                        statements.push(container);
                        (temporary, false)
                    };
                for (entry_index, entry) in entries.iter().enumerate() {
                    if matches!(
                        *entry,
                        crate::fir::FirDestructureEntry::Ignored {
                            component: None,
                            ..
                        }
                    ) {
                        continue;
                    }
                    let entry_line = self.body.destructure_entry_line(statement_id, entry_index);
                    let entry_first = self.ir.exprs.len();
                    let entry_read = self.ir.add_expr(IrExpr::GetValue(container_slot));
                    if container_stable {
                        self.ir
                            .binding_read_stability
                            .insert(entry_read, crate::ir::IrBindingStability::Stable);
                    }
                    self.set_expression_state(*initializer, LoweringState::Lowered(entry_read));
                    match *entry {
                        crate::fir::FirDestructureEntry::Binding {
                            target,
                            ty,
                            component,
                            conversion,
                            ..
                        } => {
                            let component =
                                self.expression_with_conversion(component, conversion)?;
                            let initializer = if self.shared_local_type(target).is_some() {
                                Some(self.shared_cell_new(ty, Some(component)))
                            } else {
                                Some(component)
                            };
                            let variable = self.ir.add_expr(IrExpr::Variable {
                                index: self.value_slot(target),
                                ty: ty.get(),
                                init: initializer,
                                named: true,
                            });
                            if let Some(name) = self.body.debug_value_name(target) {
                                self.ir.value_names.insert(variable, name.to_owned());
                            }
                            if parameter_destructuring {
                                self.ir.set_debug_local_provenance(
                                    variable,
                                    IrDebugLocalProvenance::DestructuredParameterComponent {
                                        depth: 0,
                                    },
                                );
                            }
                            statements.push(variable);
                        }
                        crate::fir::FirDestructureEntry::Ignored { component, .. } => {
                            if let Some(component) = component {
                                statements.push(self.expression(component)?);
                            }
                        }
                    }
                    if entry_line != 0 {
                        self.ir.settle_positions(
                            entry_first..self.ir.exprs.len(),
                            crate::ir::IrNodePosition {
                                start_line: Some(entry_line),
                                source_line: Some(entry_line),
                                end_line: Some(entry_line),
                                ..crate::ir::IrNodePosition::default()
                            },
                        );
                    } else if parameter_destructuring {
                        self.ir.settle_positions(
                            entry_first..self.ir.exprs.len(),
                            crate::ir::IrNodePosition::default(),
                        );
                    }
                }
                self.ir.add_expr(IrExpr::Block {
                    stmts: statements,
                    value: None,
                })
            }
            FirStatementKind::Loop {
                target,
                header,
                body,
            } => self.loop_statement(*target, header, *body, origin)?,
            FirStatementKind::ConstructorDelegation(call) => {
                self.checked_constructor_delegation(call)?
            }
            FirStatementKind::InterfaceDelegationInitializer {
                classifier,
                delegation,
                value,
                storage,
            } => {
                let storage = storage.get();
                self.interface_delegation_initializer(*classifier, *delegation, *value, storage)?
            }
            FirStatementKind::LocalTypeAlias => self.ir.add_expr(IrExpr::Block {
                stmts: Vec::new(),
                value: None,
            }),
            FirStatementKind::LocalDeclaration {
                declaration,
                captures,
                capture_order,
            } => self.local_class_declaration(*declaration, captures, capture_order)?,
            FirStatementKind::LocalFunction { .. } => self.ir.add_expr(IrExpr::Block {
                stmts: Vec::new(),
                value: None,
            }),
        };
        self.record_expression_origins(first_generated, lowered, origin);
        // An assignment's write dispatches where its lvalue is NAMED, not where the statement
        // begins: `b\n    .value =\n    x` puts the setter call on the `.value` line, exactly as a
        // multi-line call's dispatch returns to its selector's. Nothing else in the statement has a
        // source line of its own, so this records one for the lowered write itself.
        let target_line = self.body.statement_target_debug_line(statement_id);
        if target_line != 0 {
            self.ir.set_source_line_if_absent(lowered, target_line);
        }
        self.stamp_statement(statement_id, first_generated);
        let line = self.body.statement_debug_line(statement_id);
        if line != 0 {
            self.ir.set_statement_line(lowered, line);
            for expression in first_generated..self.ir.exprs.len() {
                self.ir
                    .record_inline_copy_call_line(expression as u32, line);
            }
        }
        self.set_statement_state(statement_id, LoweringState::Lowered(lowered));
        Ok(lowered)
    }
}

impl BodyLowering<'_> {
    /// Fold an unnamed, immutable, unshared temporary whose lowered initializer is an
    /// `IrExpr::Const` of the same canonical semantic type, so reads reuse the constant and the
    /// declaration statement is dropped.
    fn try_fold_constant_temporary(
        &mut self,
        statement_id: FirStatementId,
        target: LocalValueId,
        ty: ResolvedTy,
        init: Option<ExprId>,
    ) -> Option<ExprId> {
        if !self.body.is_foldable_temporary(target)
            || self.body.debug_value_name(target).is_some()
            || self.shared_local_type(target).is_some()
        {
            return None;
        }
        let init = init?;
        if !matches!(self.ir.expr(init), IrExpr::Const(_)) {
            return None;
        }
        let compatible = matches!(self.ir.expr(init), IrExpr::Const(IrConst::Null))
            || self.ir.logical_type(init).is_some_and(|init_ty| {
                init_ty.canonical_semantic() == ty.get().canonical_semantic()
            });
        if !compatible {
            return None;
        }
        self.folded_constant_temporaries.insert(target, init);
        self.folded_temporary_statements.insert(statement_id);
        let empty = self.ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        });
        self.set_statement_state(statement_id, LoweringState::Lowered(empty));
        Some(empty)
    }

    /// Whether `statement` declares the components of a destructured lambda parameter.
    fn is_parameter_destructure(&self, statement: FirStatementId) -> bool {
        let Some(crate::fir::FirStatementKind::Destructure { initializer, .. }) = self
            .body
            .statement(statement)
            .map(|statement| &statement.kind)
        else {
            return false;
        };
        self.body.expr(*initializer).is_some_and(|expr| {
            let FirExprKind::ValueRead(value) = expr.kind else {
                return false;
            };
            self.body.parameters().iter().any(|parameter| {
                parameter.value == value && parameter.name == FirValueParameterName::Destructured
            })
        })
    }

    pub(super) fn block_expression(
        &mut self,
        expression_id: FirExprId,
        statements: &[FirStatementId],
        result: Option<FirExprId>,
        trailing_coercion: Option<super::expression::BottomAssertionCoercion>,
    ) -> Result<(ExprId, bool), FirLoweringFailure> {
        let block_discarded = self.discarded_expression == Some(expression_id);
        let mut lowered_statements = Vec::new();
        let mut folded_any = false;
        // The statements that declare the components of destructured lambda parameters.
        let mut parameter_components = 0;
        for statement in statements.iter().copied() {
            let lowered = self.statement(statement, true)?;
            if self.folded_temporary_statements.contains(&statement) {
                folded_any = true;
                continue;
            }
            if matches!(
                self.body
                    .statement(statement)
                    .map(|statement| &statement.kind),
                Some(crate::fir::FirStatementKind::Destructure { .. })
            ) {
                let IrExpr::Block { stmts, value: None } = self.ir.expr(lowered) else {
                    return Err(FirLoweringFailure::MalformedDestructureLowering {
                        origin: self
                            .body
                            .statement(statement)
                            .expect("a checked block statement must exist")
                            .origin,
                    });
                };
                lowered_statements.extend(stmts.iter().copied());
                if self.is_parameter_destructure(statement) {
                    parameter_components = lowered_statements.len();
                }
            } else {
                lowered_statements.push(lowered);
            }
        }
        let value = result
            .map(|result| {
                if block_discarded && trailing_coercion.is_none() {
                    self.discarded_expression(result)
                } else {
                    self.lower_expression(result, trailing_coercion)
                }
            })
            .transpose()?;
        if folded_any
            && lowered_statements.is_empty()
            && !self.body.is_postfix_update(expression_id)
        {
            if let Some(value) = value {
                return Ok((value, true));
            }
        }
        if let (Some(result_fir), Some(lowered_value)) = (result, value) {
            // The parser represents a block's final expression separately from its
            // statement list, but it is still a source statement for debug mapping.
            // Carry the checked line fact onto the lowered root just as ordinary FIR
            // statements do; emission only consumes this map.
            let line = self.body.expression_debug_lines(result_fir).source;
            if line != 0 {
                self.ir.set_statement_line(lowered_value, line);
            }
        }
        // kotlinc declares a destructured parameter's components first and keeps the written body
        // as a block of its own: its locals end where the body's value is complete, before the
        // lambda's return.
        let (lowered_statements, value) = if parameter_components > 0
            && (lowered_statements.len() > parameter_components || value.is_some())
        {
            let written = lowered_statements.split_off(parameter_components);
            let written = self.ir.add_expr(IrExpr::Block {
                stmts: written,
                value,
            });
            (lowered_statements, Some(written))
        } else {
            (lowered_statements, value)
        };
        let block = self.ir.add_expr(IrExpr::Block {
            stmts: lowered_statements,
            value,
        });
        if self.body.is_postfix_update(expression_id) {
            self.ir.postfix_updates.insert(block);
        }
        if self.root_block == Some(expression_id) {
            self.lowered_root_block = Some(block);
        }
        Ok((block, false))
    }

    fn interface_delegation_initializer(
        &mut self,
        declaration: crate::fir::DeclarationId,
        delegation: u32,
        value: crate::fir::FirExprId,
        storage: crate::types::Ty,
    ) -> Result<ExprId, FirLoweringFailure> {
        let resolved = self
            .index
            .classifier_header(declaration)
            .and_then(|header| header.interface_delegations.get(delegation as usize))
            .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
        if resolved.source
            != crate::fir::ResolvedInterfaceDelegateSource::ConstructorBodyInitializer
        {
            return Err(FirLoweringFailure::MissingLocalClass(declaration));
        }
        let delegate_line = resolved.delegate_line;
        let class = self
            .ir
            .checked_classifier_classes
            .get(&declaration)
            .copied()
            .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
        let field = self
            .ir
            .checked_interface_delegation_fields
            .get(&(declaration, delegation))
            .copied()
            .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
        let previous = std::mem::replace(&mut self.in_interface_delegation_initializer, true);
        let lowered = self.expression(value);
        self.in_interface_delegation_initializer = previous;
        let value = lowered?;
        self.ir.classes[class as usize].fields[field as usize].ty = storage;
        if !self
            .ir
            .checked_interface_delegation_initializers
            .insert((declaration, delegation))
        {
            return Err(FirLoweringFailure::MissingLocalClass(declaration));
        }
        let receiver = self.ir.add_expr(IrExpr::GetValue(0));
        let store = self.ir.add_expr(IrExpr::SetField {
            receiver,
            class,
            index: field,
            value,
        });
        if let Some(line) = delegate_line {
            self.ir.set_source_line(store, line);
        }
        Ok(store)
    }

    fn local_class_declaration(
        &mut self,
        declaration: crate::fir::DeclarationId,
        captures: &[FirLocalClassCapture],
        capture_order: &[u32],
    ) -> Result<ExprId, FirLoweringFailure> {
        let first_capture = self.ir.exprs.len();
        let (classifier, values) = self.prepare_captured_class(declaration, captures)?;
        // The captured values are the arguments of every construction of the class, which kotlinc's
        // `LocalDeclarationsLowering` reads at each construction, not at the declaration. They
        // carry no line of the declaration's.
        self.ir.settle_positions(
            first_capture..self.ir.exprs.len(),
            crate::ir::IrNodePosition::default(),
        );
        self.record_capture_order(declaration, captures.len(), capture_order)?;
        if let Some(&class) = self.ir.checked_classifier_classes.get(&declaration) {
            self.settle_class_name(declaration, class);
        }
        self.local_class_captures.insert(classifier, values);
        Ok(self
            .ir
            .add_expr(match self.ir.checked_classifier_classes.get(&declaration) {
                Some(&class) => IrExpr::LocalClassDeclaration(class),
                None => IrExpr::Block {
                    stmts: Vec::new(),
                    value: None,
                },
            }))
    }

    /// Record a local class's first-use capture order for the JVM backend. The class keeps its
    /// fields, constructor prefix and construction arguments in field order; only an order that
    /// differs from it is recorded. It must name every capture field exactly once.
    pub(super) fn record_capture_order(
        &mut self,
        declaration: crate::fir::DeclarationId,
        captures: usize,
        order: &[u32],
    ) -> Result<(), FirLoweringFailure> {
        let mut seen = vec![false; captures];
        let permutation = order.len() == captures
            && order.iter().all(|&field| {
                seen.get_mut(field as usize)
                    .is_some_and(|seen| !std::mem::replace(seen, true))
            });
        if !permutation {
            return Err(FirLoweringFailure::InvalidCaptureOrder(declaration));
        }
        if order
            .iter()
            .enumerate()
            .any(|(position, &field)| position != field as usize)
        {
            let class = self
                .ir
                .checked_classifier_classes
                .get(&declaration)
                .copied()
                .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
            self.ir.class_capture_order.insert(class, order.into());
        }
        Ok(())
    }

    pub(super) fn prepare_captured_class(
        &mut self,
        declaration: crate::fir::DeclarationId,
        captures: &[FirLocalClassCapture],
    ) -> Result<(crate::types::TypeName, Vec<(ExprId, crate::types::Ty)>), FirLoweringFailure> {
        let classifier = self
            .index
            .classifier_header(declaration)
            .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?
            .classifier;
        let class = self
            .ir
            .checked_classifier_classes
            .get(&declaration)
            .copied()
            .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
        if self.local_class_captures.contains_key(&classifier) {
            return Err(FirLoweringFailure::MissingLocalClass(declaration));
        }
        if let (
            Some(crate::ir::IrClassDeclarationContext::Executable),
            Some(crate::ir::IrEnclosure::ClassInitializer(owner)),
        ) = (
            self.ir.classes[class as usize].declaration_context,
            self.enclosure,
        ) {
            self.ir.classes[class as usize].declaration_context =
                Some(crate::ir::IrClassDeclarationContext::ClassInitializer {
                    owner: self.ir.classes[owner as usize].fq_name,
                });
        }
        self.ir.classes[class as usize].enclosure = self.enclosure;
        let mut values = Vec::with_capacity(captures.len());
        let mut fields = Vec::with_capacity(captures.len());
        let mut arguments = Vec::with_capacity(captures.len());
        // Only a stored capture takes a field, in capture order. One only constructor code reads
        // stays in its constructor parameter; the prefix keeps every capture at its identity.
        let mut pre_super_fields = Vec::with_capacity(captures.len());
        for (identity, capture) in captures.iter().enumerate() {
            let identity = u32::try_from(identity).expect("too many captured class fields");
            let field = capture
                .stored
                .then(|| u32::try_from(fields.len()).expect("too many captured class fields"));
            let value = match &capture.source {
                FirLocalClassCaptureSource::Value(source) => {
                    self.ir.add_expr(IrExpr::GetValue(self.value_slot(*source)))
                }
                // A shared-cell capture is forwarded by its CELL, never by the element inside it:
                // the generated class stores the same `Ref` the enclosing callable holds, so every
                // reader sees later writes. `captured_value` unwraps the cell, which is right for a
                // read and wrong here — it hands the class's `Ref`-typed field a bare element.
                FirLocalClassCaptureSource::Captured {
                    enclosing_depth,
                    source,
                } if capture.shared_cell => {
                    self.captured_value_holder(*enclosing_depth, *source)?
                }
                FirLocalClassCaptureSource::Captured {
                    enclosing_depth,
                    source,
                } => self.captured_value(*enclosing_depth, *source)?,
                FirLocalClassCaptureSource::ClassStorage {
                    owner,
                    enclosing_depth,
                    field,
                } => self.enclosing_class_storage_read(*owner, *enclosing_depth, *field)?,
                FirLocalClassCaptureSource::ConstructorCapture { owner, field, site } => {
                    self.constructor_capture_parameter(*owner, *field, *site)?
                }
                FirLocalClassCaptureSource::CapturedClassStorage {
                    owner,
                    receiver,
                    path,
                    field,
                } => self.captured_class_storage_holder(*owner, *receiver, path, *field)?,
                FirLocalClassCaptureSource::DispatchReceiver => {
                    let slot = self
                        .dispatch_receiver_slot()
                        .ok_or(FirLoweringFailure::MissingLocalClass(declaration))?;
                    self.ir.add_expr(IrExpr::GetValue(slot))
                }
                FirLocalClassCaptureSource::EnclosingReceiver { path } => {
                    self.enclosing_receiver(path, capture.origin)?
                }
                FirLocalClassCaptureSource::CapturedImplicitReceiver {
                    enclosing_depth,
                    current,
                    depth,
                    path,
                } => {
                    let slot = self
                        .implicit_receiver_capture_slot(*enclosing_depth, *current, *depth, path)
                        .ok_or(FirLoweringFailure::MissingImplicitReceiver {
                            origin: capture.origin,
                        })?;
                    self.ir.add_expr(IrExpr::GetValue(slot))
                }
                FirLocalClassCaptureSource::ImplicitReceiver { current, depth } => {
                    let slot = self.implicit_receiver_slot(*current, *depth).ok_or(
                        FirLoweringFailure::MissingImplicitReceiver {
                            origin: capture.origin,
                        },
                    )?;
                    self.ir.add_expr(IrExpr::GetValue(slot))
                }
            };
            let crossinline_parameter = match &capture.source {
                FirLocalClassCaptureSource::Value(source) => {
                    self.crossinline_parameter_slot(*source)
                }
                FirLocalClassCaptureSource::Captured {
                    enclosing_depth,
                    source,
                } => {
                    let source = crate::fir::FirCaptureSource::Value(*source);
                    self.capture_slots
                        .get(&(*enclosing_depth, source))
                        .ok_or(FirLoweringFailure::MissingCapture {
                            enclosing_depth: *enclosing_depth,
                            source,
                        })?
                        .crossinline_parameter
                }
                FirLocalClassCaptureSource::ClassStorage { owner, field, .. }
                | FirLocalClassCaptureSource::ConstructorCapture { owner, field, .. }
                | FirLocalClassCaptureSource::CapturedClassStorage { owner, field, .. } => {
                    self.class_capture_crossinline_parameter(*owner, *field)?
                }
                FirLocalClassCaptureSource::DispatchReceiver
                | FirLocalClassCaptureSource::EnclosingReceiver { .. }
                | FirLocalClassCaptureSource::CapturedImplicitReceiver { .. }
                | FirLocalClassCaptureSource::ImplicitReceiver { .. } => None,
            };
            values.push((value, capture.ty.get()));
            if let Some(field) = field {
                fields.push(
                    IrField::new(capture.name.to_string(), capture.ty.get()).with_is_final(true),
                );
                pre_super_fields.push((identity, field));
            }
            // A captured receiver keeps what it was in source; the target spells its name.
            let receiver = capture
                .receiver
                .as_ref()
                .map(super::lower_captured_receiver);
            arguments.push(IrCtorArg {
                // A capture is synthetic: no source parameter, so no metadata value parameter.
                name: None,
                context_kind: crate::types::ContextParameterKind::None,
                ty: capture.ty.get(),
                declared_ty: None,
                is_field: field.is_some(),
                field_index: field,
                has_default: false,
                is_vararg: false,
                type_param: None,
                // A captured value is compiler-supplied, never a caller's argument: kotlinc does
                // not guard it with `checkNotNullParameter`.
                check: None,
                anonymous_super_forward: None,
                capture: Some(crate::ir::IrConstructorCapture {
                    source_name: capture.name.clone(),
                    receiver,
                    crossinline_parameter,
                    inlined: false,
                    shared_cell: capture.shared_cell,
                }),
                provenance: crate::ir::IrCtorParameterProvenance::Capture,
                capture_identity: capture.capture_identity,
            });
            if let Some(capture_identity) = capture.capture_identity {
                self.ir
                    .class_capture_identities
                    .insert((class, identity), capture_identity);
            }
            if let Some(field) = field.filter(|_| capture.shared_cell) {
                self.ir
                    .shared_class_capture_fields
                    .insert((class, field), capture.ty.get());
            }
        }
        let class = &mut self.ir.classes[class as usize];
        let prefix = u32::try_from(captures.len()).expect("too many captured class fields");
        let shifted = u32::try_from(fields.len()).expect("too many captured class fields");
        for argument in &mut class.ctor_args {
            if let Some(field) = &mut argument.field_index {
                *field = field
                    .checked_add(shifted)
                    .expect("captured class field index overflow");
            }
        }
        class.fields.splice(0..0, fields);
        class.ctor_args.splice(0..0, arguments);
        // kotlinc's LocalDeclarationsLowering stores every stored capture before the constructor
        // delegates (`this.$a = a; super(…)`), like the enclosing instance of an inner class.
        for (parameter, field) in &mut class.pre_super_param_fields {
            *parameter += prefix;
            *field += shifted;
        }
        class.pre_super_param_fields.splice(0..0, pre_super_fields);
        class.ctor_param_count += shifted;
        class.constructor_prefix_count += prefix;
        class.is_local_class = true;
        // Capture fields are spliced in front of predeclared storage, including `$$delegate_N`.
        super::interface_delegation::shift_predeclared_field_indices(self.ir, declaration, shifted);
        Ok((classifier, values))
    }
}
