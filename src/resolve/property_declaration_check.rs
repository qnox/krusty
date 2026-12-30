//! Binding property headers once and checking their bodies against the selected declaration facts.

use super::*;

impl Checker<'_> {
    /// Evaluate a const member's checked initializer before finalizing its executable root.
    pub(super) fn finish_member_property_initializer(
        &mut self,
        property: &PropDecl,
        initializer: ExprId,
        declared: Option<Ty>,
        checked: Ty,
    ) {
        if property.is_const && !checked.mentions_error() {
            let ty = declared.unwrap_or(checked);
            self.report_const_property_type(property, ty);
            let _ = self.evaluate_property_constant(initializer, ty);
        }
        self.finish_executable_root(initializer);
    }

    /// kotlinc's `TYPE_CANT_BE_USED_FOR_CONST_VAL`: a `const val` is a primitive, an unsigned
    /// integer or `String`, never nullable, reported at its `const` modifier.
    fn report_const_property_type(&mut self, property: &PropDecl, ty: Ty) {
        if ty.can_be_used_for_const_val() {
            return;
        }
        let rendered = self.diagnostic_type_name(ty, &[ty]);
        self.diags.error_named(
            property.const_span.unwrap_or(property.span),
            crate::diag::names::TYPE_CANT_BE_USED_FOR_CONST_VAL,
            format!(
                "Const 'val' has type '{rendered}'. Only primitive types and 'String' are allowed."
            ),
        );
    }

    pub(super) fn check_property(&mut self, scope: &CheckerScope<'_>, p: &PropDecl, d: DeclId) {
        self.with_scoped_capture_identities(|checker| checker.check_property_impl(scope, p, d));
    }

    fn check_property_impl(&mut self, scope: &CheckerScope<'_>, p: &PropDecl, d: DeclId) {
        let check_ordinary_property_body = self
            .selected_body_declarations
            .as_ref()
            .is_none_or(|selected| selected.contains(&p.span));
        self.check_accessor_annotations(scope, p);
        self.check_inline_property_context_parameters(scope, p);
        let suppression_depth = self.check_top_level_property_annotation_applications(scope, p);
        // An extension property's own generic type parameters (`val <T> Array<T>.length: Int`)
        // scope over its receiver, declared type, and accessor bodies — bind them (erased) so
        // `T` resolves rather than reading as an unresolved reference.
        let decl_scope = scope.child(ScopeKind::Function { receiver: None });
        let scope = &decl_scope;
        let stable_property = self
            .active_declarations
            .and_then(|active| active.top_level_property_declaration(d));
        let deferred_local_header = self.has_deferred_local_header(stable_property);
        let finalized_local_header =
            stable_property
                .zip(self.resolved_index)
                .is_some_and(|(declaration, index)| {
                    index.declaration_header(declaration).is_some_and(|header| {
                        header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                    }) && !deferred_local_header
                });
        let visible_type_parameters = scope.visible_tparams();
        let type_parameters = if finalized_local_header {
            stable_property
                .and_then(|declaration| {
                    self.finalized_type_parameters(
                        &visible_type_parameters,
                        declaration,
                        &p.type_params,
                    )
                })
                .unwrap_or_else(|| {
                    if let Some(declaration) = stable_property {
                        self.failed_local_declaration_bindings.insert(declaration);
                    }
                    visible_type_parameters.clone()
                })
        } else if deferred_local_header {
            stable_property
                .and_then(|declaration| {
                    self.finalized_type_parameters(
                        &visible_type_parameters,
                        declaration,
                        &p.type_params,
                    )
                })
                .unwrap_or_else(|| {
                    if let Some(declaration) = stable_property {
                        self.failed_local_declaration_bindings.insert(declaration);
                    }
                    visible_type_parameters.clone()
                })
        } else {
            TParams::symbolic_from_decl_with(&p.type_params, &p.type_param_bounds, &|name| {
                self.select_classifier(scope, name).found()
            })
            .alpha_renamed_declaration(
                &p.type_params,
                self.compilation_id,
                self.file_index,
                p.span.lo,
            )
        };
        scope.declare_tparams(&p.type_params, &type_parameters, |name| {
            p.reified_type_params.contains(name)
        });
        self.check_declaration_type_parameter_annotations(scope, p.span.lo);
        let owned_type_parameters = self.publish_property_type_parameter_owner(scope, p);
        if finalized_local_header || deferred_local_header {
            if let Some(declaration) = stable_property {
                if !self.record_finalized_type_parameter_bounds(
                    scope,
                    declaration,
                    &p.type_params,
                    &p.type_param_bounds,
                ) {
                    self.failed_local_declaration_bindings.insert(declaration);
                }
            }
        } else if !deferred_local_header {
            for (_, bound) in &p.type_param_bounds {
                self.check_callable_type_parameter_bound(scope, bound);
            }
        }
        self.check_duplicate_param_names(scope, &p.context_params, p.context_params.len());
        let prev_extension_receiver = self.this_extension_receiver;
        let finalized_property_facts = finalized_local_header
            .then(|| {
                let declaration = stable_property?;
                let index = self.resolved_index?;
                let signature = index.signature(declaration)?;
                let property = index
                    .property_for_declaration(declaration)
                    .and_then(|property| index.property(property))?;
                (signature.parameters.len() == p.context_params.len()
                    && property.context_parameter_count as usize == p.context_params.len()
                    && property.extension_receiver.is_some() == p.receiver.is_some())
                .then(|| {
                    (
                        signature
                            .parameters
                            .iter()
                            .map(|parameter| parameter.get())
                            .collect::<Vec<_>>(),
                        signature.result.get(),
                        property.extension_receiver.map(crate::fir::ResolvedTy::get),
                    )
                })
            })
            .flatten();
        if finalized_local_header && finalized_property_facts.is_none() {
            if let Some(declaration) = stable_property {
                self.failed_local_declaration_bindings.insert(declaration);
            }
        }
        let property_spellings = self.finalized_declaration_spellings_for_binding(stable_property);
        // For an extension property (`val Recv.name: T get() = …`), `this` inside the
        // accessors is the receiver — carried by this rung, which ends before the delegate
        // and the initializer (both evaluated receiver-less at file initialization).
        let recv_ty = p.receiver.as_ref().map(|r| {
            if let Some(receiver) = finalized_property_facts
                .as_ref()
                .and_then(|(_, _, receiver)| *receiver)
            {
                self.record_or_bind_deferred_declaration_type(
                    scope,
                    stable_property.expect("a finalized property retains its declaration"),
                    r,
                    receiver,
                    property_spellings
                        .as_ref()
                        .and_then(|spellings| spellings.receiver()),
                )
            } else if finalized_local_header {
                Ty::Error
            } else if deferred_local_header {
                self.bind_active_deferred_declaration_type(
                    scope,
                    stable_property.expect("a deferred local property retains its declaration"),
                    r,
                    property_spellings
                        .as_ref()
                        .and_then(|spellings| spellings.receiver()),
                )
            } else if p.is_companion_extension {
                self.check_associated_companion_receiver_type(scope, r)
            } else {
                self.check_declaration_type(scope, r)
            }
        });
        let inference_key = DeclKey::declaration(self.file_index, d.0);
        let explicit_type_required = p.declared_ty().is_none()
            && p.init.is_none()
            && matches!(p.getter, Some(FunBody::Block(_)));
        self.report_property_inference_before_body(p.span, explicit_type_required);
        // Diagnostics from the accessor/initializer checks below explain an `Error` inference
        // on their own (`val LOG = logger<Foo>()` reports the unresolved reference, not a
        // second inference error — kotlinc parity).
        let body_diag_mark = self.diags.diags.len();
        let context_parameter_types = p
            .context_params
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                finalized_property_facts
                    .as_ref()
                    .and_then(|(parameters, _, _)| parameters.get(index))
                    .map(|&semantic| {
                        self.record_or_bind_deferred_parameter_type(
                            scope,
                            stable_property.expect("a finalized property retains its declaration"),
                            &parameter.ty,
                            false,
                            semantic,
                            property_spellings
                                .as_ref()
                                .and_then(|spellings| spellings.param(index)),
                        )
                    })
                    .unwrap_or_else(|| {
                        if finalized_local_header {
                            Ty::Error
                        } else if deferred_local_header {
                            self.bind_active_deferred_parameter_type(
                                scope,
                                stable_property
                                    .expect("a deferred local property retains its declaration"),
                                &parameter.ty,
                                false,
                                property_spellings
                                    .as_ref()
                                    .and_then(|spellings| spellings.param(index)),
                            )
                        } else {
                            self.check_declaration_type(scope, &parameter.ty)
                        }
                    })
            })
            .collect::<Vec<_>>();
        let context_receivers = p
            .context_params
            .iter()
            .zip(context_parameter_types.iter().copied())
            .map(|(parameter, ty)| lexical_context_receiver(self.file, parameter, ty))
            .collect::<Vec<_>>();
        // A companion-associated property opens its classifier's static scope; see functions.
        let companion_classifier = recv_ty
            .filter(|_| p.is_companion_extension)
            .and_then(Ty::obj_internal);
        let value_receiver = recv_ty.filter(|_| companion_classifier.is_none());
        let block = self.enter_block_body(companion_classifier, p.is_companion_block_member);
        let resolved_property_ty = {
            let context_scope = match companion_classifier {
                Some(classifier) => {
                    scope.declaration_companion_function_child(classifier, &context_receivers)
                }
                None => scope.declaration_function_child_with_context(
                    recv_ty,
                    p.receiver
                        .as_ref()
                        .map(|receiver| lexical_receiver_declaration(self.file, receiver)),
                    &context_receivers,
                ),
            };
            let scope = &context_scope;
            for (parameter, parameter_type) in p
                .context_params
                .iter()
                .zip(context_parameter_types.iter().copied())
            {
                if parameter.name == "_" {
                    continue;
                }
                self.declare_context_parameter(scope, &parameter.name, parameter_type);
                self.record_lexical_declaration(
                    scope,
                    &parameter.name,
                    super::lexical_bindings::LexicalValueRole::Parameter(parameter.span),
                );
            }
            if let Some(rt) = value_receiver {
                self.this_labels.push((
                    p.name.clone(),
                    rt,
                    false,
                    Some(ReceiverDeclarationRole::Extension(
                        p.receiver.as_ref().expect("receiver was resolved").span,
                    )),
                ));
                let label_index = self.this_labels.len() - 1;
                let receiver_span = p.receiver.as_ref().expect("receiver was resolved").span;
                self.extension_receiver_labels
                    .push((label_index, receiver_span));
                self.this_extension_receiver = Some(receiver_span);
            }
            let finalized_result = finalized_property_facts
                .as_ref()
                .map(|(_, result, _)| *result);
            let property_annotation = p.ty.as_ref().map(|reference| match finalized_result {
                Some(result) => self.record_or_bind_deferred_declaration_type(
                    scope,
                    stable_property.expect("a finalized property retains its declaration"),
                    reference,
                    result,
                    property_spellings
                        .as_ref()
                        .and_then(|spellings| spellings.ret()),
                ),
                None if finalized_local_header => Ty::Error,
                None if deferred_local_header => self.bind_active_deferred_declaration_type(
                    scope,
                    stable_property.expect("a deferred local property retains its declaration"),
                    reference,
                    property_spellings
                        .as_ref()
                        .and_then(|spellings| spellings.ret()),
                ),
                None => self.check_declaration_type(scope, reference),
            });
            let getter_annotation = p
                .getter_ty
                .as_ref()
                .map(|reference| match finalized_result {
                    Some(result) => self.record_or_bind_deferred_declaration_type(
                        scope,
                        stable_property.expect("a finalized property retains its declaration"),
                        reference,
                        result,
                        property_spellings
                            .as_ref()
                            .and_then(|spellings| spellings.getter_ret()),
                    ),
                    None if finalized_local_header => Ty::Error,
                    None if deferred_local_header => self.bind_active_deferred_declaration_type(
                        scope,
                        stable_property.expect("a deferred local property retains its declaration"),
                        reference,
                        property_spellings
                            .as_ref()
                            .and_then(|spellings| spellings.getter_ret()),
                    ),
                    None => self.check_declaration_type(scope, reference),
                });
            if let (Some(property), Some(getter)) = (property_annotation, getter_annotation) {
                if property != Ty::Error && getter != Ty::Error && property != getter {
                    self.diags.error(
                        p.getter_ty.as_ref().expect("getter annotation exists").span,
                        format!(
                            "getter return type '{}' must be equal to the property type '{}'",
                            getter.source_name(),
                            property.source_name()
                        ),
                    );
                }
            }
            let prop_ty = property_annotation
                .or(getter_annotation)
                .or_else(|| {
                    stable_property
                        .and_then(|declaration| self.resolved_index?.signature(declaration))
                        .map(|signature| signature.result.get())
                })
                .or_else(|| {
                    self.resolved_index.is_none().then(|| {
                        self.module
                            .legacy_symbols()?
                            .source_extension_property((self.file_index, d.0))
                            .map(|signature| signature.ty)
                    })?
                })
                .or_else(|| {
                    self.resolved_index.is_none().then(|| {
                        self.module
                            .legacy_symbols()?
                            .source_props
                            .get(&(self.file_index, d.0))
                            .map(|property| property.ty)
                    })?
                })
                .unwrap_or(Ty::Error);
            let storage_ty = self
                .stable_property_storage_type(stable_property)
                .or_else(|| {
                    self.resolved_index.is_none().then(|| {
                        self.module
                            .legacy_symbols()?
                            .source_props
                            .get(&(self.file_index, d.0))
                            .and_then(|property| property.storage_ty)
                    })?
                })
                .filter(|ty| !ty.mentions_pending())
                .unwrap_or(prop_ty);
            if prop_ty != Ty::Error {
                self.property_decl_types
                    .insert((p.span.lo, p.span.hi), prop_ty);
            }
            // A top-level computed property (`val g: T get() = …`) emits a static `getG()`, its getter
            // checked against the declared type. A stored property with no value receiver (top-level,
            // or a `companion { … }` block's, whose receiver is its classifier) binds `field`.
            let has_backing_field =
                value_receiver.is_none() && p.context_params.is_empty() && p.init.is_some();
            if let Some(g) = p
                .getter
                .as_ref()
                .filter(|body| self.should_check_selected_fun_body(body))
            {
                let result = super::accessor_bodies::GetterResult {
                    ty: prop_ty,
                    field: has_backing_field.then_some(storage_ty),
                    declared: p.declared_ty().is_some(),
                    declaration: stable_property,
                };
                self.check_getter_body(scope, p, g, result);
            }
            // A setter body: an extension property's is checked with `this` = receiver; a top-level
            // backing-field property's binds `field` to the property type. Both bind the value param.
            if let Some((setter, body)) = p
                .setter
                .as_ref()
                .and_then(|setter| setter.body.as_ref().map(|body| (setter, body)))
                .filter(|(_, body)| self.should_check_selected_fun_body(body))
            {
                let field_ty = has_backing_field.then_some(storage_ty);
                self.check_setter_body(scope, p, setter, body, prop_ty, field_ty);
            }
            if value_receiver.is_some() {
                self.extension_receiver_labels.pop();
                self.this_labels.pop();
            }
            prop_ty
        };
        let jvm_field_span = self
            .resolved_annotation_in_scope(scope, &p.annotations, "kotlin/jvm/JvmField")
            .map(|annotation| Span::new(annotation.at, annotation.span.hi));
        if let Some(span) = jvm_field_span.filter(|_| self.ty_is_value_class(resolved_property_ty))
        {
            self.diags.report_error(
                span,
                crate::diagnostic_wording::inapplicable_jvm_field(
                    self.file.language.reference,
                    crate::diagnostic_wording::InapplicableJvmField::ValueClassType,
                ),
            );
        }
        self.this_extension_receiver = prev_extension_receiver;
        // A delegated property's delegate expression (`by Del()`) must be type-checked so its
        // (and its sub-expressions') types are recorded for the lowering of `x$delegate`.
        if let Some(de) = p.delegate.filter(|_| check_ordinary_property_body) {
            let this_ref = recv_ty.unwrap_or(Ty::Null);
            let mut site =
                DelegateConventionSite::of(p, None, recv_ty, self.file.language.reference);
            let (dt, _) = self.check_delegate_getvalue(
                scope,
                de,
                Ty::Null,
                this_ref,
                Some(resolved_property_ty),
                &mut site,
            );
            if p.is_var {
                self.record_delegate_setvalue(scope, de, dt, this_ref, resolved_property_ty, site);
            }
            self.finish_executable_root(de);
        }
        if let Some(init) = p.init.filter(|_| check_ordinary_property_body) {
            let declared = if p.explicit_backing_field.is_some() {
                self.stable_property_storage_type(stable_property)
                    .or_else(|| {
                        self.resolved_index.is_none().then(|| {
                            self.module
                                .legacy_symbols()?
                                .source_props
                                .get(&(self.file_index, d.0))
                                .and_then(|property| property.storage_ty)
                        })?
                    })
                    .filter(|ty| !ty.mentions_pending() && !ty.mentions_error())
            } else {
                (!resolved_property_ty.mentions_error()).then_some(resolved_property_ty)
            };
            // An initializer has no function to return from: `return` in it is prohibited.
            let it = self.with_ret_allowed(Ty::Unit, false, |c| {
                match declared.filter(|_| p.declared_ty().is_some()) {
                    Some(expected) => c.expr_declared(scope, init, expected),
                    None => c.expr(scope, init),
                }
            });
            let declared_type = p.declared_ty().is_some();
            self.report_initializer_open_formals(
                scope,
                init,
                declared.filter(|_| declared_type).map(|d| (it, d)),
            );
            if !declared_type {
                if let Some(declaration) = stable_property {
                    self.record_inferred_property_publication(
                        declaration,
                        init,
                        resolved_property_ty,
                    );
                }
            }
            if let Some(declared) = declared {
                if p.declared_ty().is_some() {
                    let actual =
                        self.recorded_expression_type_for_expected(scope, init, it, declared);
                    self.narrow_platform_value(declared, init, PlatformNarrowing::Declaration);
                    self.expect_assignable(
                        declared,
                        actual,
                        self.value_diagnostic_span(init, actual),
                        "property initializer",
                    );
                }
            }
            // A `const val`'s initializer is part of its stable declaration payload. Fold it only
            // after ordinary checking has bound every constant read and selected every operator;
            // the evaluator consumes those exact decisions and cannot mistake an overloaded
            // convention for a builtin operation. The payload is also attached to this root
            // expression so checked FIR emits a literal rather than a runtime `<clinit>` program.
            if p.is_const && !resolved_property_ty.mentions_error() {
                self.report_const_property_type(p, resolved_property_ty);
                if let Some(folded) = self.evaluate_property_constant(init, resolved_property_ty) {
                    self.resolved_constants.insert(init, folded);
                } else if checked_integer_constant(self.checked_constant_context(), init)
                    == Some(IntegerConstant::DivisionByZero)
                {
                    // The expression adapts as an `Int` constant, but it has no magnitude to
                    // publish. kotlinc reports this instead of a type mismatch.
                    self.diags.error(
                        self.span(init),
                        "const 'val' initializer must be a constant value.".to_string(),
                    );
                }
            }
            self.finish_executable_root(init);
        }
        // The signature passes leave the type `Error` without a diagnostic; the checker reports the
        // inference failure only when neither the getter nor the initializer diagnosed itself — the
        // same coverage the signature passes had (top-level, non-extension, init or getter, no
        // delegate), now with the unresolved-reference cascade suppressed.
        if check_ordinary_property_body
            && resolved_property_ty == Ty::Error
            // A stable declaration with no published signature is already owned by Pass 1's
            // signature diagnostic. Pass 2 still checks its body for independent errors, but must
            // not invent a second generic inference error after consuming the compact failure.
            && !self.stable_signature_failed(stable_property)
            && p.receiver.is_none()
            && p.declared_ty().is_none()
            && (p.init.is_some() || p.getter.is_some())
            && p.delegate.is_none()
        {
            self.report_property_inference_failure(
                inference_key,
                p.span,
                &p.name,
                body_diag_mark,
                explicit_type_required,
            );
        }
        self.leave_block_body(block);
        self.restore_type_parameter_owners(owned_type_parameters);
        self.active_lexical_policies.truncate(suppression_depth);
    }

    pub(super) fn report_property_inference_failure(
        &mut self,
        key: DeclKey,
        declaration_span: Span,
        name: &str,
        body_diag_mark: usize,
        explicit_type_required: bool,
    ) {
        if explicit_type_required {
            return;
        }
        match self
            .module
            .legacy_symbols()
            .and_then(|symbols| symbols.property_inference_failures.get(&key).cloned())
        {
            Some(PropertyInferenceFailure::Recursive { span }) => {
                self.diags.error(span, RECURSIVE_INFERENCE_MESSAGE);
            }
            Some(PropertyInferenceFailure::UninitializedReads(reads)) => {
                for (span, name) in reads {
                    self.diags.report_error(
                        span,
                        crate::diagnostic_wording::uninitialized_variable(&name),
                    );
                }
            }
            Some(PropertyInferenceFailure::Untypeable) | None
                if !self.diags.diags[body_diag_mark..]
                    .iter()
                    .any(|diagnostic| diagnostic.severity == crate::diag::Severity::Error) =>
            {
                self.diags
                    .error(declaration_span, cannot_infer_property_message(name));
            }
            Some(PropertyInferenceFailure::Untypeable) | None => {}
        }
    }

    pub(super) fn stable_signature_failed(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> bool {
        declaration.is_some_and(|declaration| {
            self.resolved_index
                .is_some_and(|index| index.signature(declaration).is_none())
        })
    }

    pub(super) fn report_property_inference_before_body(
        &mut self,
        declaration_span: Span,
        explicit_type_required: bool,
    ) {
        if explicit_type_required {
            self.diags
                .error(declaration_span, EXPLICIT_PROPERTY_TYPE_MESSAGE);
        }
    }

    /// A concrete result constraint available without resolving every read in a local property's
    /// initializer. This is intentionally a lower bound, not a type answer: callers feed it back as
    /// an expectation and accept it only if the ordinary semantic checker validates the complete
    /// expression. It breaks bounded self-reference such as `next?.index ?: current` without ever
    /// publishing `Pending` or asking lowering to infer.
    pub(super) fn local_property_inference_constraint(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Option<Ty> {
        let usable = |ty: Ty| (ty != Ty::Error && !ty.mentions_pending()).then_some(ty);
        let constrained_join = |left: Ty, right: Ty| {
            if left == right || self.receiver_is_assignable(right, left) {
                Some(left)
            } else if self.receiver_is_assignable(left, right) {
                Some(right)
            } else {
                None
            }
        };
        match self.file.expr(expression) {
            Expr::IntLit(_) => Some(Ty::Int),
            Expr::LongLit(_) => Some(Ty::Long),
            Expr::UIntLit(_) => Some(Ty::UInt),
            Expr::ULongLit(_) => Some(Ty::ULong),
            Expr::DoubleLit(_) => Some(Ty::Double),
            Expr::FloatLit(_) => Some(Ty::Float),
            Expr::BoolLit(_) => Some(Ty::Boolean),
            Expr::CharLit(_) => Some(Ty::Char),
            Expr::StringLit(_) | Expr::Template(_) => Some(Ty::String),
            Expr::Name(name) => self.lookup(scope, name).and_then(|local| usable(local.ty)),
            Expr::NotNull { operand } => self
                .local_property_inference_constraint(scope, *operand)
                .map(Ty::non_null),
            Expr::Unary { op, operand } => match op {
                UnOp::Not => Some(Ty::Boolean),
                UnOp::Neg | UnOp::Plus => self.local_property_inference_constraint(scope, *operand),
            },
            Expr::Elvis { lhs, rhs } => {
                let left = self
                    .local_property_inference_constraint(scope, *lhs)
                    .map(Ty::non_null);
                let right = self.local_property_inference_constraint(scope, *rhs);
                match (left, right) {
                    (Some(left), Some(right)) => constrained_join(left, right),
                    (Some(known), None) | (None, Some(known)) => Some(known),
                    (None, None) => None,
                }
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let left = self.local_property_inference_constraint(scope, *lhs);
                let right = self.local_property_inference_constraint(scope, *rhs);
                if matches!(
                    op,
                    BinOp::Lt
                        | BinOp::Le
                        | BinOp::Gt
                        | BinOp::Ge
                        | BinOp::Eq
                        | BinOp::Ne
                        | BinOp::And
                        | BinOp::Or
                        | BinOp::RefEq
                        | BinOp::RefNe
                ) {
                    return Some(Ty::Boolean);
                }
                match (left, right) {
                    (Some(left), Some(right)) => {
                        binary_result(&self.fed_source(), *op, left, right).ok()
                    }
                    (Some(known), None) | (None, Some(known))
                        if known.is_numeric() || known == Ty::Char || known == Ty::String =>
                    {
                        binary_result(&self.fed_source(), *op, known, known).ok()
                    }
                    _ => None,
                }
            }
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                let then_ty = self.local_property_inference_constraint(scope, *then_branch);
                let else_ty = self.local_property_inference_constraint(scope, *else_branch);
                match (then_ty, else_ty) {
                    (Some(left), Some(right)) => constrained_join(left, right),
                    (Some(known), None) | (None, Some(known)) => Some(known),
                    (None, None) => None,
                }
            }
            Expr::Block {
                trailing: Some(trailing),
                ..
            } => self.local_property_inference_constraint(scope, *trailing),
            // A member read with an unresolved receiver is exactly the recursive edge this helper
            // is meant to leave open. Its sibling/branch supplies the constraint; the full checker
            // then resolves this read through the provisional SourceMember overlay.
            Expr::Member { .. }
            | Expr::SafeCall { .. }
            | Expr::SafeIndex { .. }
            | Expr::SafeIndexIncDec { .. }
            | Expr::Call { .. }
            | Expr::Index { .. }
            | Expr::CallableRef { .. }
            | Expr::ExtensionAccess { .. }
            | Expr::RangeTo { .. }
            | Expr::InRange { .. }
            | Expr::IncDec { .. }
            | Expr::Try { .. }
            | Expr::When { .. }
            | Expr::As { .. }
            | Expr::Is { .. }
            | Expr::Lambda { .. }
            | Expr::AnnotationArrayLiteral(_)
            | Expr::NullLit
            | Expr::Throw { .. }
            | Expr::Return { .. }
            | Expr::Break { .. }
            | Expr::Continue { .. }
            | Expr::UnsupportedAnnotationArgument(_)
            | Expr::If {
                else_branch: None, ..
            }
            | Expr::Block { trailing: None, .. } => None,
        }
    }
}

pub(in crate::resolve) struct ClassBodyPropertyContext<'a, 's> {
    pub(in crate::resolve) dispatch_scope: &'a CheckerScope<'s>,
    pub(in crate::resolve) class: &'a ClassDecl,
    pub(in crate::resolve) declaration: DeclId,
    pub(in crate::resolve) current_owner: Option<TypeName>,
    pub(in crate::resolve) body_local_class: bool,
    pub(in crate::resolve) is_anonymous_object: bool,
    pub(in crate::resolve) dispatch_arguments: &'a [Ty],
    pub(in crate::resolve) default_owned_class: bool,
}

impl Checker<'_> {
    pub(in crate::resolve) fn check_class_body_property(
        &mut self,
        scope: &CheckerScope<'_>,
        context: ClassBodyPropertyContext<'_, '_>,
        bp_index: usize,
        bp: &PropDecl,
    ) {
        let ClassBodyPropertyContext {
            dispatch_scope,
            class: cl,
            declaration: d,
            current_owner,
            body_local_class,
            is_anonymous_object,
            dispatch_arguments,
            default_owned_class,
        } = context;
        self.with_scoped_capture_identities(|checker| {
            let selected_property =
                checker.class_body_property_is_selected(d, bp_index, bp, default_owned_class);
            if !selected_property {
                let declaration = checker.active_declarations.and_then(|active| {
                    active.class_body_property_declaration(
                        d,
                        u32::try_from(bp_index).expect("too many class properties"),
                    )
                });
                checker.check_bodyless_property_bounds(scope, bp, declaration);
                return;
            }
            checker.check_inline_property_context_parameters(scope, bp);
            let property_suppression_depth = checker.push_property_declaration_policies(
                scope,
                &bp.annotations,
                &bp.annotation_args,
            );
            let check_ordinary_property_body = checker.class_ordinary_property_body_is_selected(
                d,
                bp_index,
                bp,
                default_owned_class,
            );
            // This is the body-property ordinal, not the constructor-prefixed source
            // ordinal. A demanded local property has already bound its complete header in
            // Pass 1; an absent spelling marker is the sole signal that Pass 2 owns it.
            let stable_property = checker.active_declarations.map(|active| {
                active
                    .class_body_property_declaration(
                        d,
                        u32::try_from(bp_index).expect("too many class properties"),
                    )
                    .expect("active class body property has no stable declaration")
            });
            let deferred_property_header = checker.has_deferred_local_header(stable_property);
            let finalized_local_property_header = body_local_class && !deferred_property_header;
            let mut body_inferred_property_type = None;
            // The property's type parameters get their own rung and retire with this iteration.
            let property_scope = scope.child(ScopeKind::Function { receiver: None });
            let scope = &property_scope;
            let visible_type_parameters = scope.visible_tparams();
            let property_tparams = if finalized_local_property_header {
                stable_property
                    .and_then(|declaration| {
                        checker.finalized_type_parameters(
                            &visible_type_parameters,
                            declaration,
                            &bp.type_params,
                        )
                    })
                    .unwrap_or_else(|| {
                        if let Some(declaration) = stable_property {
                            checker
                                .failed_local_declaration_bindings
                                .insert(declaration);
                        }
                        visible_type_parameters.clone()
                    })
            } else if deferred_property_header {
                checker.bind_deferred_type_parameters(
                    scope,
                    &bp.type_params,
                    &bp.type_param_bounds,
                    bp.span.lo,
                    true,
                )
            } else {
                visible_type_parameters
                    .symbolic_extended_with(&bp.type_params, &bp.type_param_bounds, &|name| {
                        checker.select_classifier(scope, name).found()
                    })
                    .alpha_renamed_declaration(
                        &bp.type_params,
                        checker.compilation_id,
                        checker.file_index,
                        bp.span.lo,
                    )
            };
            checker.resolved_declaration_type_parameters.insert(
                bp.span.lo,
                bp.type_params
                    .iter()
                    .map(|source| {
                        property_tparams
                            .bound(source)
                            .ty_param_name()
                            .unwrap_or(source)
                            .to_string()
                    })
                    .collect(),
            );
            scope.declare_property_tparams(bp, &property_tparams);
            let owned_type_parameters = checker.publish_property_type_parameter_owner(scope, bp);
            checker.check_declaration_type_parameter_annotations(scope, bp.span.lo);
            if finalized_local_property_header {
                if let Some(declaration) = stable_property {
                    if !checker.record_finalized_type_parameter_bounds(
                        scope,
                        declaration,
                        &bp.type_params,
                        &bp.type_param_bounds,
                    ) {
                        checker
                            .failed_local_declaration_bindings
                            .insert(declaration);
                    }
                }
            } else if !deferred_property_header {
                checker.check_callable_type_parameter_bounds(scope, &bp.type_param_bounds);
            }
            checker.check_duplicate_param_names(scope, &bp.context_params, bp.context_params.len());
            let initializer_scope = scope.child(ScopeKind::Block);
            if body_local_class {
                checker.declare_property_initializer_class_storage_capture(
                    &initializer_scope,
                    d,
                    &bp.name,
                );
            }
            let source_property_index = cl.props.len() + bp_index;
            let source_member = crate::libraries::SourceMember::ClassProperty {
                file: checker.file_index,
                owner: d.0,
                property: source_property_index as u32,
            };
            let stable_storage =
                stable_property
                    .zip(checker.resolved_index)
                    .and_then(|(declaration, index)| {
                        index
                            .property_for_declaration(declaration)
                            .and_then(|property| index.property(property))
                            .and_then(|property| property.storage_type)
                            .map(|storage| storage.get())
                    });
            let stable_result = stable_property
                .zip(checker.resolved_index)
                .and_then(|(declaration, index)| index.signature(declaration))
                .map(|signature| signature.result.get())
                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending());
            let stable_property_shape =
                stable_property
                    .zip(checker.resolved_index)
                    .and_then(|(declaration, index)| {
                        let property = index.property_for_declaration(declaration)?;
                        index.property(property)
                    });
            let stable_context_types = stable_property
                .zip(checker.resolved_index)
                .and_then(|(declaration, index)| index.signature(declaration))
                .filter(|signature| signature.parameters.len() == bp.context_params.len())
                .map(|signature| {
                    signature
                        .parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>()
                });
            let property_spellings =
                checker.finalized_declaration_spellings_for_binding(stable_property);
            let finalized_property_shape_matches = stable_property_shape.is_some_and(|shape| {
                shape.context_parameter_count as usize == bp.context_params.len()
                    && shape.extension_receiver.is_some() == bp.receiver.is_some()
            });
            if finalized_local_property_header
                && (stable_result.is_none()
                    || stable_context_types.is_none()
                    || !finalized_property_shape_matches)
            {
                if let Some(declaration) = stable_property {
                    checker
                        .failed_local_declaration_bindings
                        .insert(declaration);
                }
            }
            let extension_receiver = bp.receiver.as_ref().map(|receiver| {
                if deferred_property_header {
                    return checker.bind_active_deferred_declaration_type(
                        scope,
                        stable_property.expect("a deferred local property retains its declaration"),
                        receiver,
                        property_spellings
                            .as_ref()
                            .and_then(|spellings| spellings.receiver()),
                    );
                }
                match stable_property_shape.and_then(|shape| shape.extension_receiver) {
                    Some(semantic) if finalized_local_property_header => checker
                        .record_or_bind_deferred_declaration_type(
                            scope,
                            stable_property
                                .expect("a finalized local property retains its declaration"),
                            receiver,
                            semantic.get(),
                            property_spellings
                                .as_ref()
                                .and_then(|spellings| spellings.receiver()),
                        ),
                    None if finalized_local_property_header => Ty::Error,
                    _ => checker.check_declaration_type(scope, receiver),
                }
            });
            let checked_property_annotation = bp.ty.as_ref().map(|declared| {
                if deferred_property_header {
                    return checker.bind_active_deferred_declaration_type(
                        scope,
                        stable_property.expect("a deferred local property retains its declaration"),
                        declared,
                        property_spellings
                            .as_ref()
                            .and_then(|spellings| spellings.ret()),
                    );
                }
                match stable_result {
                    Some(semantic) if finalized_local_property_header => checker
                        .record_or_bind_deferred_declaration_type(
                            scope,
                            stable_property
                                .expect("a finalized local property retains its declaration"),
                            declared,
                            semantic,
                            property_spellings
                                .as_ref()
                                .and_then(|spellings| spellings.ret()),
                        ),
                    None if finalized_local_property_header => Ty::Error,
                    _ => checker.check_declaration_type(scope, declared),
                }
            });
            let checked_getter_annotation = bp.getter_ty.as_ref().map(|declared| {
                if deferred_property_header {
                    return checker.bind_active_deferred_declaration_type(
                        scope,
                        stable_property.expect("a deferred local property retains its declaration"),
                        declared,
                        property_spellings
                            .as_ref()
                            .and_then(|spellings| spellings.getter_ret()),
                    );
                }
                match stable_result {
                    Some(semantic) if finalized_local_property_header => checker
                        .record_or_bind_deferred_declaration_type(
                            scope,
                            stable_property
                                .expect("a finalized local property retains its declaration"),
                            declared,
                            semantic,
                            property_spellings
                                .as_ref()
                                .and_then(|spellings| spellings.getter_ret()),
                        ),
                    None if finalized_local_property_header => Ty::Error,
                    _ => checker.check_declaration_type(scope, declared),
                }
            });
            if let (Some(property), Some(getter)) =
                (checked_property_annotation, checked_getter_annotation)
            {
                if property != Ty::Error && getter != Ty::Error && property != getter {
                    checker.diags.error(
                        bp.getter_ty
                            .as_ref()
                            .expect("getter annotation exists")
                            .span,
                        format!(
                            "getter return type '{}' must be equal to the property type '{}'",
                            getter.source_name(),
                            property.source_name(),
                        ),
                    );
                }
            }
            let checked_declared_property =
                checked_property_annotation.or(checked_getter_annotation);
            let checked_property_context_receivers = bp
                .context_params
                .iter()
                .enumerate()
                .map(|(index, parameter)| {
                    if deferred_property_header {
                        let ty = checker.bind_active_deferred_parameter_type(
                            scope,
                            stable_property
                                .expect("a deferred local property retains its declaration"),
                            &parameter.ty,
                            parameter.is_vararg,
                            property_spellings
                                .as_ref()
                                .and_then(|spellings| spellings.param(index)),
                        );
                        return lexical_context_receiver(checker.file, parameter, ty);
                    }
                    let ty = match stable_context_types
                        .as_ref()
                        .and_then(|types| types.get(index))
                    {
                        Some(&semantic) if finalized_local_property_header => checker
                            .record_or_bind_deferred_parameter_type(
                                scope,
                                stable_property
                                    .expect("a finalized local property retains its declaration"),
                                &parameter.ty,
                                parameter.is_vararg,
                                semantic,
                                property_spellings
                                    .as_ref()
                                    .and_then(|spellings| spellings.param(index)),
                            ),
                        None if finalized_local_property_header => Ty::Error,
                        _ => checker.check_declaration_type(scope, &parameter.ty),
                    };
                    lexical_context_receiver(checker.file, parameter, ty)
                })
                .collect::<Vec<_>>();
            let declared_property = current_owner
                .and_then(|owner| {
                    let source = checker.fed_source();
                    let receiver = scope.this_ty().unwrap_or(Ty::obj_name(owner));
                    let callables = crate::symbol_resolver::declared_member_callables(
                        &source, receiver, &bp.name,
                    );
                    let properties = callables.properties();
                    let property = properties
                        .iter()
                        .find(|property| match stable_property {
                            Some(stable) => property.stable_declaration == Some(stable),
                            None => property.source_member == Some(source_member),
                        })
                        .or_else(|| {
                            // Retained legacy checkers have no active declaration inventory.
                            if stable_property.is_some() {
                                return None;
                            }
                            let mut candidates =
                                properties
                                    .iter()
                                    .filter(|property| match extension_receiver {
                                        Some(receiver) => {
                                            property.kind
                                                == crate::libraries::PropKind::MemberExtension
                                                && property.receiver == Some(receiver)
                                        }
                                        None => property.kind == crate::libraries::PropKind::Member,
                                    });
                            let selected = candidates.next()?;
                            candidates.next().is_none().then_some(selected)
                        })?;
                    Some((
                        property.ty,
                        checker
                            .explicit_backing_field_types
                            .get(&(bp.span.lo, bp.span.hi))
                            .copied()
                            .or(stable_storage),
                    ))
                })
                .or_else(|| {
                    stable_result.map(|result| {
                        (
                            result,
                            checker
                                .explicit_backing_field_types
                                .get(&(bp.span.lo, bp.span.hi))
                                .copied()
                                .or(stable_storage),
                        )
                    })
                });
            let inference_key =
                DeclKey::member(checker.file_index, d.0, source_property_index as u32);
            let explicit_type_required = bp.declared_ty().is_none()
                && bp.init.is_none()
                && matches!(bp.getter, Some(FunBody::Block(_)));
            checker.report_property_inference_before_body(bp.span, explicit_type_required);
            // Diagnostics from the initializer/accessor checks below explain an `Error`
            // inference on their own (kotlinc parity: only the unresolved reference is
            // reported); the inference error is emitted after the accessor checks only
            // when they stayed silent.
            let body_diag_mark = checker.diags.diags.len();
            if let Some(init) = bp.init.filter(|_| check_ordinary_property_body) {
                // A solved inferred signature is the initializer's output, never its
                // contextual input. Feeding the Pass-1 result back here can bind an
                // otherwise unbound generic call (`val x = Result.failure(...)`) and hide
                // the required inference diagnostic. Only source-written property/storage
                // types constrain the ordinary Pass-2 initializer.
                let declared = checked_declared_property
                    .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                    .map(|property_ty| {
                        if bp.explicit_backing_field.is_some() {
                            declared_property
                                .and_then(|(_, field_ty)| field_ty)
                                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                                .unwrap_or(property_ty)
                        } else {
                            property_ty
                        }
                    });
                let prechecked_storage = bp
                    .explicit_backing_field
                    .as_ref()
                    .filter(|field| field.ty.is_none())
                    .and_then(|_| {
                        checker
                            .explicit_backing_field_types
                            .get(&(bp.span.lo, bp.span.hi))
                            .copied()
                    });
                // An initializer has no function to return from: `return` in it is
                // prohibited.
                let it = checker.with_ret_allowed(Ty::Unit, false, |c| {
                    match (prechecked_storage, declared) {
                        (Some(storage), _) => storage,
                        (None, Some(expected)) => {
                            // The declared type is the initializer's committed expected
                            // type: an `Int` constant expression adapts to a declared
                            // `Long` exactly as it does for a top-level property or a
                            // local.
                            let nominal = c.expr_declared(&initializer_scope, init, expected);
                            c.recorded_expression_type_for_expected(
                                &initializer_scope,
                                init,
                                nominal,
                                expected,
                            )
                        }
                        (None, None) => c.expr(&initializer_scope, init),
                    }
                });
                if declared.is_none() && it != Ty::Error {
                    let inferred = checker.inferred_declaration_value_ty(init, it);
                    if let Some(declaration) = stable_property {
                        checker.record_inferred_property_publication(declaration, init, inferred);
                    }
                    body_inferred_property_type = Some(inferred);
                }
                if bp.declared_ty().is_none() {
                    checker.report_unbound_call_result_type_parameter(&initializer_scope, init);
                }
                if let Some(declared) = declared {
                    checker.narrow_platform_value(declared, init, PlatformNarrowing::Declaration);
                    checker.expect_assignable(
                        declared,
                        it,
                        checker.value_diagnostic_span(init, it),
                        "property initializer",
                    );
                }
                if prechecked_storage.is_none() {
                    checker.finish_member_property_initializer(bp, init, declared, it);
                }
            }
            // A delegated member property's delegate expression (`by Del()`) — type-check it so
            // its (and its sub-expressions') types are recorded for the `x$delegate` field lowering.
            if let Some(de) = bp.delegate.filter(|_| check_ordinary_property_body) {
                let owner = Ty::obj_args_name(
                    current_owner.expect("a checked member property has an owning class"),
                    dispatch_arguments,
                );
                // kotlinc gives a script's properties no dispatch receiver: their delegates
                // see `null` and a reference without the script, like a top-level property.
                let dispatch = (!checker.is_script_receiver(owner)).then_some(owner);
                let owner_ref = dispatch.unwrap_or(Ty::Null);
                let this_ref = extension_receiver.unwrap_or(owner_ref);
                let expected_property = checked_declared_property
                    .filter(|ty| !ty.mentions_error() && !ty.mentions_pending());
                let mut site = DelegateConventionSite::of(
                    bp,
                    dispatch,
                    extension_receiver,
                    checker.file.language.reference,
                );
                site.dispatch_diagnostic_name = Some(if is_anonymous_object {
                    crate::fir::ResolvedDelegateDispatchName::Anonymous
                } else {
                    crate::fir::ResolvedDelegateDispatchName::Source(
                        class_declaration_label(&cl.name).into(),
                    )
                });
                let (dt, delegate_ret) = checker.check_delegate_getvalue(
                    &initializer_scope,
                    de,
                    owner_ref,
                    this_ref,
                    expected_property,
                    &mut site,
                );
                if expected_property.is_none() {
                    body_inferred_property_type = delegate_ret
                        .filter(|ty| *ty != Ty::Error)
                        .map(inferred_declaration_ty);
                }
                if bp.is_var {
                    let property_ty = expected_property
                        .or(delegate_ret)
                        .or_else(|| {
                            declared_property
                                .map(|(property_ty, _)| property_ty)
                                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                        })
                        .unwrap_or(Ty::Error);
                    checker.record_delegate_setvalue(
                        &initializer_scope,
                        de,
                        dt,
                        this_ref,
                        property_ty,
                        site,
                    );
                }
                checker.finish_executable_root(de);
            }
            // A property's accessor bodies are checked like methods, with `field` bound to
            // the backing-field type (the implicit-`this` scope of props is already active).
            // A member extension accessor uses the extension receiver as `this`.
            let dispatch_extension_receiver = checker.this_extension_receiver;
            let outer_symbolic_signature_inference = checker.symbolic_signature_inference;
            if let Some(receiver) = extension_receiver {
                checker.this_labels.push((
                    bp.name.clone(),
                    receiver,
                    false,
                    Some(ReceiverDeclarationRole::Extension(
                        bp.receiver.as_ref().expect("receiver was resolved").span,
                    )),
                ));
                let label_index = checker.this_labels.len() - 1;
                let receiver_span = bp.receiver.as_ref().expect("receiver was resolved").span;
                checker
                    .extension_receiver_labels
                    .push((label_index, receiver_span));
                checker.this_extension_receiver = Some(receiver_span);
                checker.symbolic_signature_inference = true;
            }
            let mut prop_ty = checked_declared_property
                .or_else(|| declared_property.map(|(property_ty, _)| property_ty))
                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                .or(body_inferred_property_type)
                .or_else(|| {
                    checker
                        .property_decl_types
                        .get(&(bp.span.lo, bp.span.hi))
                        .copied()
                })
                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                .unwrap_or(Ty::Error);
            if !prop_ty.mentions_error() && !prop_ty.mentions_pending() {
                checker
                    .property_decl_types
                    .insert((bp.span.lo, bp.span.hi), prop_ty);
                if body_local_class && bp.declared_ty().is_none() {
                    checker.record_checked_source_member_result(
                        source_member,
                        stable_property,
                        prop_ty,
                    );
                }
                if body_local_class {
                    if let Some(owner) = current_owner {
                        checker.record_checked_local_property(
                            owner,
                            bp,
                            source_member,
                            stable_property,
                            prop_ty,
                            cl.is_interface(),
                        );
                        if bp.declared_ty().is_none()
                            && deferred_property_header
                            && extension_receiver.is_some()
                        {
                            checker.record_deferred_member_extension_property(
                                dispatch_scope,
                                owner,
                                bp,
                                super::body_local_property_selection::DeferredBodyProperty {
                                    source_member,
                                    stable_declaration: stable_property,
                                    interface: cl.is_interface(),
                                },
                                Some(prop_ty),
                            );
                        }
                    }
                }
            }
            {
                let accessor_tparam_scope =
                    dispatch_scope.child(ScopeKind::Function { receiver: None });
                accessor_tparam_scope.declare_property_tparams(bp, &property_tparams);
                let accessor_scope = accessor_tparam_scope.declaration_function_child_with_context(
                    extension_receiver,
                    bp.receiver
                        .as_ref()
                        .map(|receiver| lexical_receiver_declaration(checker.file, receiver)),
                    &checked_property_context_receivers,
                );
                let scope = &accessor_scope;
                // The class-body rung already carries dispatch properties. An accessor is
                // a child method scope, so it inherits that rung without cloning the whole
                // property set. `expr_inner_name` compares exact receiver coordinates and
                // therefore still gives a nearer extension receiver priority.
                for receiver in &checked_property_context_receivers {
                    if let Some(name) = receiver.name() {
                        checker.declare(scope, name, receiver.ty, false);
                        checker.record_context_declaration(scope, name, receiver);
                    }
                }
                let field_ty = (bp.receiver.is_none() && bp.context_params.is_empty()).then_some(
                    declared_property
                        .and_then(|(_, field_ty)| field_ty)
                        .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                        .unwrap_or(prop_ty),
                );
                if let Some(getter) = bp.getter.as_ref().filter(|body| {
                    checker.class_property_accessor_is_selected(body, bp.getter_inline)
                }) {
                    let result = accessor_bodies::GetterResult {
                        ty: prop_ty,
                        field: field_ty
                            .filter(|_| backing_field_binding::getter_declares_field(bp)),
                        declared: bp.declared_ty().is_some(),
                        declaration: stable_property,
                    };
                    checker.check_getter_body(scope, bp, getter, result);
                    if bp.declared_ty().is_none()
                        && (prop_ty.mentions_error() || prop_ty.mentions_pending())
                    {
                        if let FunBody::Expr(body) = getter {
                            if let Some(inferred) = checker
                                .expr_types
                                .get(body.0 as usize)
                                .copied()
                                .map(|it| checker.inferred_declaration_value_ty(*body, it))
                                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending())
                            {
                                prop_ty = inferred;
                                checker
                                    .property_decl_types
                                    .insert((bp.span.lo, bp.span.hi), prop_ty);
                                if body_local_class {
                                    checker.record_checked_source_member_result(
                                        source_member,
                                        stable_property,
                                        prop_ty,
                                    );
                                    if let Some(owner) = current_owner {
                                        checker.record_checked_local_property(
                                            owner,
                                            bp,
                                            source_member,
                                            stable_property,
                                            prop_ty,
                                            cl.is_interface(),
                                        );
                                        if deferred_property_header && extension_receiver.is_some()
                                        {
                                            checker.record_deferred_member_extension_property(
                                                dispatch_scope,
                                                owner,
                                                bp,
                                                super::body_local_property_selection::DeferredBodyProperty {
                                                    source_member,
                                                    stable_declaration: stable_property,
                                                    interface: cl.is_interface(),
                                                },
                                                Some(prop_ty),
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(setter) = &bp.setter {
                    if let Some(body) = setter.body.as_ref().filter(|body| {
                        checker.class_property_accessor_is_selected(body, setter.is_inline)
                    }) {
                        checker.check_setter_body(scope, bp, setter, body, prop_ty, field_ty);
                    }
                }
            }
            // Same kotlinc-parity rule as top-level properties: the signature passes leave
            // an unannotated property's failed inference as a bare `Error`; report it here
            // only when the initializer/getter did not diagnose itself. Coverage matches
            // the retired signature-pass sites: eager initializers and block getters (any
            // receiver), expression getters only for non-extension properties.
            let getter_covered = match &bp.getter {
                Some(FunBody::Block(_)) => true,
                Some(FunBody::Expr(_)) => bp.receiver.is_none(),
                _ => false,
            };
            if check_ordinary_property_body
                && bp.ty.is_none()
                && prop_ty == Ty::Error
                // Pass 1 already emitted the declaration-owned reason this stable
                // signature failed. Recovery still checks the accessor/initializer for
                // independent errors, but must not add a generic inference diagnostic.
                && !checker.stable_signature_failed(stable_property)
                && (bp.init.is_some() || getter_covered)
            {
                checker.report_property_inference_failure(
                    inference_key,
                    bp.span,
                    &bp.name,
                    body_diag_mark,
                    explicit_type_required,
                );
            }
            if extension_receiver.is_some() {
                checker.extension_receiver_labels.pop();
                checker.this_labels.pop();
            }
            checker.this_extension_receiver = dispatch_extension_receiver;
            checker.symbolic_signature_inference = outer_symbolic_signature_inference;
            checker.restore_type_parameter_owners(owned_type_parameters);
            checker
                .active_lexical_policies
                .truncate(property_suppression_depth);
        });
    }
}
