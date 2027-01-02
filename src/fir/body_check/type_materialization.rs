//! Publication of checker types and stable selected results into FIR expression nodes.

use super::*;

impl BodyFirChecker<'_> {
    pub(super) fn record_expression_suspension(&mut self, source: ExprId) {
        let invoke = match self.info.expr_lowers.get(&source) {
            Some(
                ExprLowering::Invoke { kind, .. } | ExprLowering::SafePropertyInvoke { kind, .. },
            ) => match kind {
                InvokeKind::Function { suspend, .. } => *suspend,
                InvokeKind::Operator { target, .. } => target.suspends(),
            },
            Some(ExprLowering::ReceiverFnInvoke { suspend, .. }) => *suspend,
            _ => false,
        };
        if self.info.convention_call_suspends(source) || invoke {
            self.body.direct_suspension = true;
        }
    }

    pub(super) fn finalize_inline_plan(
        &self,
        source: ExprId,
        kind: &mut FirExprKind,
    ) -> Result<(), BodyCheckFailure> {
        let call = match kind {
            FirExprKind::Call(call)
            | FirExprKind::ComparisonCall { call, .. }
            | FirExprKind::ContainmentCall { call, .. } => call,
            _ => return Ok(()),
        };
        super::inline_body_plan::finalize(&self.body, call).map_err(|_| {
            self.failure(
                self.file.expr_span(source),
                BodyCheckFailureKind::UnsupportedCallShape,
            )
        })
    }

    pub(super) fn expression_origin(
        &mut self,
        expression: ExprId,
    ) -> Result<OriginId, BodyCheckFailure> {
        let span = self
            .file
            .expr_span(expression)
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        Ok(self.origins.source(self.source, span))
    }

    pub(super) fn statement_origin(
        &mut self,
        statement: StmtId,
    ) -> Result<OriginId, BodyCheckFailure> {
        let span = self
            .file
            .stmt_spans
            .get(statement.0 as usize)
            .copied()
            .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        Ok(self.origins.source(self.source, span))
    }

    pub(super) fn expression_type(
        &self,
        expression: ExprId,
    ) -> Result<ResolvedTy, BodyCheckFailure> {
        // A selected callable's result is the final call-site specialization. The general
        // expression table can still carry the declaration-owned symbolic result from an earlier
        // contextual probe (`invoke<T>(() -> T): T`), while the committed target has already bound
        // it (`T = Nothing`). FIR must publish the selected semantic result; otherwise a callee-local
        // type parameter escapes into a non-generic caller even though resolution is complete.
        if let Some(result) = self
            .info
            .selected_expression_result(expression)
            .and_then(|result| ResolvedTy::new(result).ok())
        {
            return Ok(result);
        }
        let semantic = self.info.semantic_ty(expression);
        if let Ok(ty) = ResolvedTy::new(semantic) {
            return Ok(ty);
        }
        // Local inferred callables are finalized after the active Pass-2 file is checked. The
        // checker's expression table can therefore still carry its local collection marker even
        // though the selected call already has a stable declaration and the active-file index now
        // owns the final type. Consume that exact selected identity; never repeat lookup here.
        let declaration = self
            .info
            .resolved_calls
            .get(&expression)
            .and_then(|call| match call {
                ResolvedCall::Member(selected) => selected.member.stable_declaration,
                ResolvedCall::TopLevel(selected) => selected.stable_declaration,
                ResolvedCall::Companion(selected) => selected.stable_declaration,
                ResolvedCall::Extension(selected) => selected.stable_declaration,
                ResolvedCall::MemberExtension {
                    stable_declaration, ..
                } => *stable_declaration,
                ResolvedCall::LocalFunction(selected) => selected.sig.stable_declaration,
            });
        if let Some(result) = declaration
            .and_then(|declaration| self.index.signature(declaration))
            .map(|signature| signature.result)
        {
            return Ok(result);
        }
        // A body-local inferred property may have been finalized after the legacy checker recorded
        // this access. Its selected property identity is stable even when the transient expression
        // table still contains the earlier `Error` marker. Consume the published signature exactly
        // as the callable path above does; FIR must not preserve or reinterpret that marker.
        let property_declaration = match self.info.expr_lowers.get(&expression) {
            Some(ExprLowering::MemberPropertyRead {
                stable_declaration, ..
            })
            | Some(ExprLowering::MemberExtensionPropertyRead {
                stable_declaration, ..
            }) => *stable_declaration,
            Some(ExprLowering::TopLevelPropertyGet(access))
            | Some(ExprLowering::ExtensionPropertyGet { access }) => {
                access.property.stable_declaration
            }
            _ => None,
        };
        if let Some(result) = property_declaration
            .and_then(|declaration| self.index.signature(declaration))
            .map(|signature| signature.result)
        {
            return Ok(result);
        }
        ResolvedTy::new(semantic).map_err(|error| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::UnpublishableType(error),
            )
        })
    }

    pub(super) fn resolved_type(&self, span: Span, ty: Ty) -> Result<ResolvedTy, BodyCheckFailure> {
        ResolvedTy::new(ty).map_err(|error| {
            self.failure(Some(span), BodyCheckFailureKind::UnpublishableType(error))
        })
    }

    /// The written target of the cast `cast`, with the type arguments the checker inferred from
    /// the operand when the target spelled none (`list as MutableList`): the cast's own type.
    pub(super) fn cast_target_with_inferred_arguments(&self, cast: ExprId, written: Ty) -> Ty {
        let inferred = self.info.semantic_ty(cast).non_null();
        let classifier = written.non_null();
        if !classifier.type_args().is_empty()
            || inferred.type_args().is_empty()
            || inferred.obj_internal() != classifier.obj_internal()
        {
            return written;
        }
        if written.is_nullable() {
            Ty::nullable(inferred)
        } else {
            inferred
        }
    }

    pub(super) fn add_expression(
        &mut self,
        source: ExprId,
        mut kind: FirExprKind,
    ) -> Result<FirExprId, BodyCheckFailure> {
        self.record_expression_suspension(source);
        self.finalize_inline_plan(source, &mut kind)?;
        let origin = self.expression_origin(source)?;
        let semantic = self.info.semantic_ty(source);
        let stable = match &kind {
            FirExprKind::Call(call) => match &call.target {
                FirCallTarget::Module(callable) => self
                    .index
                    .callable(*callable)
                    .and_then(|callable| self.index.signature(callable.declaration))
                    .and_then(|signature| {
                        let bindings = call
                            .substitutions
                            .iter()
                            .filter_map(|substitution| {
                                let FirTypeParameterRef::Module(parameter) = substitution.parameter
                                else {
                                    return None;
                                };
                                self.index
                                    .type_parameter_semantic_name(parameter)
                                    .map(|name| (name.to_owned(), substitution.value.get()))
                            })
                            .collect::<crate::fx_hash::HashMap<_, _>>();
                        ResolvedTy::new(crate::types::ty_subst_keep_unbound(
                            signature.result.get(),
                            &bindings,
                        ))
                        .ok()
                    }),
                FirCallTarget::External { result, .. }
                | FirCallTarget::Intrinsic { result, .. }
                | FirCallTarget::Classifier { result, .. }
                | FirCallTarget::Super { result, .. } => Some(*result),
            },
            FirExprKind::PropertyRead {
                target:
                    FirPropertyTarget::Module {
                        property,
                        inline_splice: None,
                    },
                substitutions,
                ..
            } => self
                .index
                .property_declaration(*property)
                .and_then(|declaration| self.index.signature(declaration))
                .and_then(|signature| {
                    let bindings = substitutions
                        .iter()
                        .filter_map(|substitution| {
                            let FirTypeParameterRef::Module(parameter) = substitution.parameter
                            else {
                                return None;
                            };
                            self.index
                                .type_parameter_semantic_name(parameter)
                                .map(|name| {
                                    (
                                        crate::types::TyParamName::from(name),
                                        substitution.value.get(),
                                    )
                                })
                        })
                        .collect::<crate::symbol_resolver::GSigBinds>();
                    ResolvedTy::new(crate::types::ty_subst_keep_unbound(
                        signature.result.get(),
                        &bindings,
                    ))
                    .ok()
                }),
            FirExprKind::PropertyRead {
                target: FirPropertyTarget::External { result, .. },
                ..
            } => Some(*result),
            FirExprKind::Block {
                result: Some(result),
                ..
            } => self.body.expr(*result).map(|result| result.ty),
            _ => None,
        };
        let stable_more_concrete = semantic.mentions_ty_param()
            && stable.is_some_and(|stable| !stable.get().mentions_ty_param());
        let ty = if semantic.mentions_error() || stable_more_concrete {
            crate::trace_compiler!(
                "fir",
                "expression publication uses stable type expression={source:?} span={:?} ast={:?} semantic={semantic:?} kind={:?}",
                self.file.expr_span(source),
                self.file.expr(source),
                std::mem::discriminant(&kind),
            );
            stable.ok_or_else(|| {
                self.failure(
                    self.file.expr_span(source),
                    BodyCheckFailureKind::UnpublishableType(crate::fir::UnpublishableType::Error),
                )
            })?
        } else if let Some(declared) = self.unnarrowed_top_level_read(source, &kind) {
            self.resolved_type(
                self.file
                    .expr_span(source)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                declared,
            )?
        } else {
            self.expression_type(source)?
        };
        let form = self.source_form(source, &kind);
        let expression = self.body.add_expr(FirExpr { origin, ty, kind });
        self.record_generated_class_provenance(source, expression);
        self.record_reference_lifting_site(source, expression);
        if let Some(form) = form {
            self.body.record_source_form(expression, form);
        }
        if self.info.enhanced_values.contains(&source)
            && matches!(
                self.body.expr(expression).map(|e| &e.kind),
                Some(FirExprKind::Call(_))
            )
        {
            self.body.mark_enhanced_result(expression);
        }
        Ok(expression)
    }

    /// The declared type a smart-cast top-level property read keeps where the checker classified
    /// it before its smart cast, as an equality operand.
    fn unnarrowed_top_level_read(&self, source: ExprId, kind: &FirExprKind) -> Option<Ty> {
        (matches!(kind, FirExprKind::PropertyRead { .. })
            && matches!(self.file.expr(source), crate::ast::Expr::Name(_)))
        .then(|| self.info.unnarrowed_dispatch_calls.get(&source).copied())
        .flatten()
    }

    /// The source form of `source` that checking it to `kind` does not show: a constant that is
    /// not a literal as source wrote it, or an operation written as an explicit call.
    fn source_form(&self, source: ExprId, kind: &FirExprKind) -> Option<crate::fir::FirSourceForm> {
        let call = matches!(
            self.file.expr(source),
            crate::ast::Expr::Call { .. } | crate::ast::Expr::SafeCall { .. }
        );
        match kind {
            FirExprKind::Constant(_) if call => Some(crate::fir::FirSourceForm::FoldedCall),
            FirExprKind::Constant(_) => self
                .info
                .resolved_constants
                .contains_key(&source)
                .then_some(crate::fir::FirSourceForm::DeclarationRead),
            // Only an operation with an operator form needs telling apart: a unary operator or a
            // compiler-owned operation such as `String.plus`.
            FirExprKind::Unary { .. } if call => Some(crate::fir::FirSourceForm::ExplicitCall),
            FirExprKind::Call(checked)
                if call && matches!(checked.target, FirCallTarget::Intrinsic { .. }) =>
            {
                Some(crate::fir::FirSourceForm::ExplicitCall)
            }
            FirExprKind::ImplicitConversion { conversion, .. }
                if !call
                    && matches!(conversion.kind, FirConversionKind::NumericConversion { .. })
                    && matches!(self.file.expr(source), crate::ast::Expr::Member { .. }) =>
            {
                Some(crate::fir::FirSourceForm::PropertyRead)
            }
            FirExprKind::Block { .. }
                if self
                    .file
                    .incdec_accesses
                    .get(&source)
                    .is_some_and(|access| {
                        matches!(
                            self.file.stmt(access.store),
                            crate::ast::Stmt::AssignIndex { .. }
                        )
                    }) =>
            {
                Some(crate::fir::FirSourceForm::IndexedUpdate)
            }
            _ => None,
        }
    }

    pub(super) fn add_expression_with_type(
        &mut self,
        source: ExprId,
        ty: ResolvedTy,
        mut kind: FirExprKind,
    ) -> Result<FirExprId, BodyCheckFailure> {
        self.record_expression_suspension(source);
        self.finalize_inline_plan(source, &mut kind)?;
        let origin = self.expression_origin(source)?;
        let form = self.source_form(source, &kind);
        let expression = self.body.add_expr(FirExpr { origin, ty, kind });
        self.record_generated_class_provenance(source, expression);
        self.record_reference_lifting_site(source, expression);
        if let Some(form) = form {
            self.body.record_source_form(expression, form);
        }
        Ok(expression)
    }

    /// Carry the naming provenance the file's local-class walk gave `source` onto its FIR node,
    /// with its lexical owner as a stable classifier declaration.
    fn record_generated_class_provenance(&mut self, source: ExprId, expression: FirExprId) {
        let info = self.info;
        let Some(provenance) = info.generated_class_names.reference(self.file, source) else {
            return;
        };
        self.record_class_name_provenance(provenance, expression);
    }

    /// Carry one naming provenance onto the FIR node `expression` a target realizes as a class.
    pub(super) fn record_class_name_provenance(
        &mut self,
        provenance: &crate::ast::LocalClassNameProvenance,
        expression: FirExprId,
    ) {
        if let Some(provenance) = self.stable_class_name_provenance(provenance) {
            self.body
                .set_generated_class_provenance(expression, provenance);
        }
    }

    /// Record the settled name of local or anonymous class `transient` (stable `class`), when
    /// resolution changed what the file's naming walk numbered.
    pub(super) fn record_settled_class_name(
        &mut self,
        transient: crate::ast::DeclId,
        class: crate::fir::DeclarationId,
    ) {
        let info = self.info;
        let Some(provenance) = info.generated_class_names.classes.get(&transient) else {
            return;
        };
        if let Some(provenance) = self.stable_class_name_provenance(provenance) {
            self.body.set_settled_class_name(class, provenance);
        }
    }

    /// A naming provenance with its lexical owner as a stable classifier declaration.
    fn stable_class_name_provenance(
        &self,
        provenance: &crate::ast::LocalClassNameProvenance,
    ) -> Option<crate::fir::FirGeneratedClassProvenance> {
        let lexical_owner =
            match provenance.lexical_owner {
                // The walk names the parser classifier that lexically contains the node. After
                // actualization that parser node is the expect class, whose header is gone, and the
                // same binding is aliased onto the actual classifier that is emitted. The surviving
                // header is the owner the JVM class is realized from.
                Some(owner) => Some(self.session.active_source.as_ref().and_then(|active| {
                    active.canonical_classifier_declaration(owner, self.index)
                })?),
                None => None,
            };
        Some(crate::fir::FirGeneratedClassProvenance {
            lexical_owner,
            segments: provenance.segments.clone().into_boxed_slice(),
            ordinal: provenance.ordinal,
            parents: provenance.parents.clone().into_boxed_slice(),
        })
    }

    pub(super) fn checked_storage_read(
        &mut self,
        source: ExprId,
        storage_ty: ResolvedTy,
        kind: FirExprKind,
    ) -> Result<FirExprId, BodyCheckFailure> {
        self.checked_storage_read_with_lateinit(source, storage_ty, kind, None)
    }

    pub(super) fn checked_storage_read_with_lateinit(
        &mut self,
        source: ExprId,
        storage_ty: ResolvedTy,
        kind: FirExprKind,
        lateinit_name: Option<&str>,
    ) -> Result<FirExprId, BodyCheckFailure> {
        self.checked_storage_read_with_declared_type(
            source,
            storage_ty,
            storage_ty,
            kind,
            lateinit_name,
        )
    }

    /// Check a read of `kind` whose backing slot has type `storage_ty` and whose source
    /// declaration has type `declared_ty` (`componentN()` return type vs. explicit annotation on an
    /// immutable positional destructuring binding).
    pub(super) fn checked_storage_read_with_declared_type(
        &mut self,
        source: ExprId,
        storage_ty: ResolvedTy,
        declared_ty: ResolvedTy,
        kind: FirExprKind,
        lateinit_name: Option<&str>,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let origin = self.expression_origin(source)?;
        let mut value = self.body.add_expr(FirExpr {
            origin,
            ty: storage_ty,
            kind,
        });
        if let Some(name) = lateinit_name {
            value = self.body.add_expr(FirExpr {
                origin,
                ty: storage_ty,
                kind: FirExprKind::LateinitRead {
                    value,
                    name: name.into(),
                },
            });
        }
        // The stable binding is authoritative for a lexical read. During the two-pass cutover the
        // legacy checker can leave an `Error` cache entry for a nested function-type spelling even
        // though Pass 1 has already published the complete parameter type. Do not copy that stale
        // cache marker into FIR; use the selected binding type. Pending types remain hard errors.
        // A smart-cast argument whose parameter accepts the declared type keeps its own value.
        let semantic = self
            .info
            .unnarrowed_dispatch_calls
            .get(&source)
            .copied()
            .unwrap_or_else(|| self.info.semantic_ty(source));
        let flow = self.info.semantic_ty(source);
        if !flow.mentions_error()
            && flow.non_null() != Ty::Nothing
            && flow.without_enhanced_spelling() != declared_ty.get().without_enhanced_spelling()
        {
            self.body.mark_smart_cast_read(value);
        }
        let result_ty = if semantic.mentions_error()
            || semantic.without_enhanced_spelling() == declared_ty.get().without_enhanced_spelling()
        {
            storage_ty
        } else {
            self.resolved_type(
                self.file
                    .expr_span(source)
                    .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?,
                semantic,
            )?
        };
        Ok(self.stored_value_view(value, storage_ty, result_ty, origin))
    }

    /// `value`, read from storage of `storage_ty`, as the checked flow sees it: `result_ty`, a
    /// smart cast or unboxing of the stored value, or the value itself when the two agree.
    pub(super) fn stored_value_view(
        &mut self,
        value: FirExprId,
        storage_ty: ResolvedTy,
        result_ty: ResolvedTy,
        origin: OriginId,
    ) -> FirExprId {
        // A Unit local/capture/property is already stored as the language singleton. Resolution
        // may expose its classifier view (`kotlin/Unit`) for member selection, but that is not a
        // void-effect-to-value conversion. Preserve the stored read directly so lowering neither
        // manufactures a second singleton nor leaves the original slot value on the stack.
        let stored_unit_view = storage_ty.get().canonical_semantic() == Ty::Unit
            && result_ty.get() == crate::types::stored_value_ty(Ty::Unit);
        // A read view only ever narrows its storage. Between two nullable references that is a
        // smart cast (`a is String?` on a `CharSequence?`), not the nullability widening an
        // argument boundary would read the same pair as.
        // Similarly, a primitive/inline storage binding narrowed via a smart cast on its wider
        // declared type (for example `val (a: Any, _) = pair; if (a is String) a.length`) needs an
        // explicit cast after boxing, never a bare boxing widening.
        // An enhanced Java type and the platform type it spells are one view, not a cast: the
        // read stays a plain read of the storage.
        // `T & Any` is also spelled as `T` with its bound narrowed, which a catch parameter is
        // bound as: reading one spelling through the other converts nothing.
        let compact = |ty: Ty| match ty.kind() {
            crate::types::TyKind::DefinitelyNotNull(parameter) => parameter.definitely_non_null(),
            _ => ty,
        };
        let distinct_view = storage_ty.get().without_enhanced_spelling()
            != result_ty.get().without_enhanced_spelling();
        if distinct_view && compact(storage_ty.get()) == compact(result_ty.get()) {
            return value;
        }
        let nullable_narrowing = distinct_view
            && storage_ty.get().is_nullable()
            && result_ty.get().is_nullable()
            && storage_ty.get().is_reference()
            && result_ty.get().is_reference();
        let boxed_smart_cast = distinct_view
            && !storage_ty.get().is_reference()
            && result_ty.get().is_reference()
            && result_ty.get().non_null() != storage_ty.get().non_null()
            && result_ty.get().non_null().kotlin_class_internal() != Some(crate::types::wk::any());
        let conversion = (!stored_unit_view && !nullable_narrowing && !boxed_smart_cast)
            .then(|| self.selected_type_conversion(storage_ty, result_ty, origin))
            .flatten()
            .or_else(|| {
                (!stored_unit_view
                    && distinct_view
                    && (storage_ty.get().is_reference() || boxed_smart_cast)
                    && result_ty.get().is_reference())
                .then_some(FirConversion {
                    origin,
                    kind: super::arguments::checked_smart_cast(storage_ty, result_ty),
                })
            });
        let Some(conversion) = conversion else {
            return value;
        };
        self.body.add_expr(FirExpr {
            origin,
            ty: result_ty,
            kind: FirExprKind::ImplicitConversion { value, conversion },
        })
    }
}
