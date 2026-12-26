//! Translation of checker-selected source property accesses into stable checked FIR nodes.

use super::*;
use crate::fir::PropertyId;

pub(super) struct ExternalPropertyTarget {
    pub(super) property: crate::fir::ExternalPropertyId,
    pub(super) receiver: Option<Ty>,
    pub(super) parameters: Vec<Ty>,
    pub(super) result: Ty,
    pub(super) extension_receiver_parameter: Option<u32>,
    /// Whether this selected read is a constant-value expression for Kotlin metadata.
    pub(super) metadata_constant_read: bool,
    /// The language role its provider attached to the selected getter.
    pub(super) semantic_role: Option<crate::types::SemanticCallRole>,
    /// The receiver applied as the member's generic declaring class, when it names a subclass.
    pub(super) declaring_receiver: Option<Ty>,
}

type SelectedPropertyRead = (
    Option<DeclarationId>,
    Option<ExternalPropertyTarget>,
    Option<FirReceiver>,
    Option<FirReceiver>,
    Vec<crate::resolve::ResolvedContextArgument>,
    Box<[FirTypeSubstitution]>,
);

/// The getter, receivers, context arguments, and substitutions of one selected property read.
/// A prefix increment publishes this same access twice.
#[derive(Clone, Copy)]
struct PropertyReadAccess<'a> {
    target: &'a FirPropertyTarget,
    dispatch_receiver: Option<FirReceiver>,
    extension_receiver: Option<FirReceiver>,
    context_arguments: &'a [FirReceiver],
    substitutions: &'a [FirTypeSubstitution],
}

/// The property an increment reads and writes, once resolution has chosen it.
struct PropertyIncDecTarget<'a> {
    declaration: Option<DeclarationId>,
    external_getter: Option<ExternalPropertyTarget>,
    external_setter: Option<ExternalPropertyTarget>,
    dispatch_receiver: Option<FirReceiver>,
    extension_receiver: Option<FirReceiver>,
    context_args: &'a [crate::resolve::ResolvedContextArgument],
}

/// Property whose own accessor body `declaration` checks. A nested initializer is not an accessor
/// and therefore keeps the enclosing accessor property supplied by the body-check session.
pub(super) fn accessor_property(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
) -> Option<PropertyId> {
    index
        .declaration_anchor(declaration)
        .filter(|anchor| anchor.kind == crate::fir::DeclarationKind::Accessor)
        .and_then(|anchor| anchor.owner)
        .and_then(|property| index.property_for_declaration(property))
}

impl BodyFirChecker<'_> {
    /// A statement `field++` in its accessor, or a property update reached through an implicit
    /// receiver. Local and captured storage is owned by `local_increments`; this boundary returns
    /// `None` when the name does not select property storage.
    pub(super) fn property_inc_dec_statement(
        &mut self,
        statement: StmtId,
        decrement: bool,
        prefix: bool,
        origin: OriginId,
    ) -> Result<Option<FirStatementId>, BodyCheckFailure> {
        if matches!(
            self.info.stmt_lowers.get(&statement),
            Some(StmtLowering::BackingFieldWrite { .. })
        ) {
            let property = self.enclosing_property_for_statement(statement)?;
            let span = self
                .file
                .stmt_spans
                .get(statement.0 as usize)
                .copied()
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let resolution = self
                .info
                .resolved_inc_dec
                .get(&IncDecSite::Statement(statement))
                .copied()
                .ok_or_else(|| {
                    self.failure(
                        Some(span),
                        BodyCheckFailureKind::UnsupportedStatement(StatementForm::IncDec),
                    )
                })?;
            let object = self.backing_field_write_object(statement);
            let dispatch_receiver = self.backing_field_dispatch_receiver(
                property,
                origin,
                Some(span),
                object.as_ref(),
            )?;
            let read = self.body.add_expr(FirExpr {
                origin,
                ty: self.resolved_type(span, resolution.receiver_ty)?,
                kind: FirExprKind::BackingFieldRead {
                    target: property,
                    dispatch_receiver,
                },
            });
            let convention = if decrement { "dec" } else { "inc" };
            let updated_kind = if self
                .info
                .resolved_stmt_operator_call(statement, convention)
                .is_some()
            {
                self.zero_arg_statement_operator_call_on_value(statement, convention, read)?
            } else {
                FirExprKind::Unary {
                    operation: if decrement {
                        FirUnaryOperation::Decrement
                    } else {
                        FirUnaryOperation::Increment
                    },
                    operand: read,
                }
            };
            let updated = self.body.add_expr(FirExpr {
                origin,
                ty: self.resolved_type(span, resolution.updated_ty)?,
                kind: updated_kind,
            });
            let write = self.body.add_expr(FirExpr {
                origin,
                ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
                kind: FirExprKind::BackingFieldWrite {
                    target: property,
                    dispatch_receiver,
                    value: updated,
                    conversion: None,
                },
            });
            return Ok(Some(self.body.add_statement(FirStatement {
                origin,
                kind: FirStatementKind::Expression(write),
            })));
        }
        let Some(kind) = self.implicit_property_inc_dec(statement, decrement, prefix)? else {
            return Ok(None);
        };
        let write = self.body.add_expr(FirExpr {
            origin,
            ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
            kind,
        });
        Ok(Some(self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(write),
        })))
    }

    /// The current-module property whose accessor a `super` property access selected.
    fn super_property(
        &self,
        span: Option<Span>,
        target: &crate::resolve::ResolvedSuperCall,
    ) -> Result<crate::fir::PropertyId, BodyCheckFailure> {
        target
            .property_declaration
            .and_then(|declaration| self.index.property_for_declaration(declaration))
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))
    }

    /// Preserve an already-selected dependency property reached through `super` as a PROPERTY
    /// operation. The provider identity remains opaque; only the non-virtual dispatch fact crosses
    /// FIR/common IR. Source-module properties retain their existing stable accessor-call path
    /// until their property declaration identity is available on the selected accessor.
    pub(super) fn selected_super_property_read(
        &mut self,
        expression: ExprId,
        target: &crate::resolve::ResolvedSuperCall,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let Some(property) = target.external_property else {
            let span = self.file.expr_span(expression);
            let cause = self.expression_origin(expression)?;
            let property = self.super_property(span, target)?;
            return self.selected_super_call_at(
                span,
                cause,
                Some(expression),
                &[],
                target,
                crate::fir::FirSuperCallKind::PropertyGetter(property),
            );
        };
        let span = self.file.expr_span(expression);
        let cause = self.expression_origin(expression)?;
        if !target.params.is_empty() {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        }
        let (target, dispatch_receiver) =
            self.external_super_property_parts(span, cause, property, target, None)?;
        Ok(FirExprKind::PropertyRead {
            target,
            dispatch_receiver: Some(dispatch_receiver),
            extension_receiver: None,
            context_arguments: Box::new([]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        })
    }

    fn external_super_property_parts(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        property: crate::fir::ExternalPropertyId,
        target: &crate::resolve::ResolvedSuperCall,
        value_type: Option<ResolvedTy>,
    ) -> Result<(FirPropertyTarget, FirReceiver), BodyCheckFailure> {
        let dispatch_receiver = self
            .materialize_implicit_receiver(cause, span, &target.receiver)?
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        let receiver = Some(resolved(target.receiver.ty)?);
        let property_target = FirPropertyTarget::External {
            dispatch_type: receiver,
            property,
            receiver,
            parameters: value_type.into_iter().collect(),
            result: resolved(target.ret)?,
            extension_receiver_parameter: None,
            dispatch: crate::fir::FirPropertyDispatch::Super {
                owner: target.owner,
                interface: target.interface,
            },
            metadata_constant_read: false,
            semantic_role: None,
        };
        Ok((property_target, dispatch_receiver))
    }

    /// Write counterpart of [`Self::selected_super_property_read`].
    pub(super) fn selected_super_property_write(
        &mut self,
        span: Option<Span>,
        cause: OriginId,
        value: ExprId,
        target: &crate::resolve::ResolvedSuperCall,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let Some(property) = target.external_property else {
            let property = self.super_property(span, target)?;
            return self.selected_super_call_at(
                span,
                cause,
                None,
                std::slice::from_ref(&value),
                target,
                crate::fir::FirSuperCallKind::PropertySetter(property),
            );
        };
        let [value_type] = target.params.as_slice() else {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        };
        let value_type = ResolvedTy::new(*value_type)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let (target, dispatch_receiver) =
            self.external_super_property_parts(span, cause, property, target, Some(value_type))?;
        let (checked_value, conversion) = self.checked_assigned_value(value, value_type, cause)?;
        Ok(FirExprKind::PropertyWrite {
            target,
            dispatch_receiver: Some(dispatch_receiver),
            extension_receiver: None,
            context_arguments: Box::new([]),
            value: checked_value,
            conversion,
            substitutions: Box::new([]),
            delegated_forwarder: None,
        })
    }

    fn external_property_getter(
        property: &crate::libraries::PropertyInfo,
        extension: bool,
    ) -> Option<ExternalPropertyTarget> {
        let getter = &property.getter;
        let identity = getter.external_property_identity?;
        let mut parameters = getter.params.clone();
        let (receiver, extension_receiver_parameter) = if extension {
            let receiver_position = property.context_count.min(parameters.len());
            if receiver_position >= parameters.len() {
                return None;
            }
            if let Some(singleton) = getter.singleton_dispatch.as_deref() {
                (
                    Some(singleton.ty()),
                    Some(u32::try_from(receiver_position).ok()?),
                )
            } else {
                parameters.remove(receiver_position);
                (property.receiver, None)
            }
        } else {
            (None, None)
        };
        Some(ExternalPropertyTarget {
            declaring_receiver: None,
            property: identity,
            receiver,
            parameters,
            result: property.ty,
            extension_receiver_parameter,
            metadata_constant_read: property.metadata_constant_read,
            semantic_role: property.getter.semantic_role,
        })
    }

    pub(super) fn external_member_getter(
        getter: &crate::symbol_resolver::ResolvedMember,
    ) -> Option<ExternalPropertyTarget> {
        Some(ExternalPropertyTarget {
            declaring_receiver: None,
            property: getter.member.external_property_identity?,
            receiver: Some(getter.receiver),
            parameters: getter.member.params.clone(),
            result: getter.ret,
            extension_receiver_parameter: None,
            metadata_constant_read: false,
            semantic_role: getter.member.semantic_role,
        })
    }

    fn external_member_setter(
        receiver: Ty,
        setter: &crate::libraries::LibraryCallable,
    ) -> Option<ExternalPropertyTarget> {
        Some(ExternalPropertyTarget {
            declaring_receiver: None,
            property: setter.external_property_identity?,
            receiver: Some(receiver),
            parameters: setter.params.clone(),
            result: setter.ret,
            extension_receiver_parameter: None,
            metadata_constant_read: false,
            semantic_role: None,
        })
    }

    fn external_property_setter(
        property: &crate::libraries::PropertyInfo,
        extension: bool,
    ) -> Option<ExternalPropertyTarget> {
        let setter = property.setter.as_ref()?;
        let identity = setter.external_property_identity?;
        let mut parameters = setter.params.clone();
        let (receiver, extension_receiver_parameter) = if extension {
            let receiver_position = property.context_count.min(parameters.len());
            if receiver_position >= parameters.len() {
                return None;
            }
            if let Some(singleton) = setter.singleton_dispatch.as_deref() {
                (
                    Some(singleton.ty()),
                    Some(u32::try_from(receiver_position).ok()?),
                )
            } else {
                parameters.remove(receiver_position);
                (property.receiver, None)
            }
        } else {
            (None, None)
        };
        Some(ExternalPropertyTarget {
            declaring_receiver: None,
            property: identity,
            receiver,
            parameters,
            result: setter.ret,
            extension_receiver_parameter,
            metadata_constant_read: false,
            semantic_role: None,
        })
    }

    pub(super) fn enclosing_property_id(&self) -> Option<PropertyId> {
        if let Some(property) = self.enclosing_property {
            return Some(property);
        }
        let mut declaration = DeclarationId::from_raw(self.body.owner().raw());
        loop {
            if let Some(property) = self.index.property_for_declaration(declaration) {
                return Some(property);
            }
            declaration = self.index.declaration_anchor(declaration)?.owner?;
        }
    }

    pub(super) fn enclosing_property(
        &self,
        expression: ExprId,
    ) -> Result<PropertyId, BodyCheckFailure> {
        self.enclosing_property_id().ok_or_else(|| {
            self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStablePropertyTarget,
            )
        })
    }

    pub(super) fn enclosing_property_for_statement(
        &self,
        statement: StmtId,
    ) -> Result<PropertyId, BodyCheckFailure> {
        self.enclosing_property_id().ok_or_else(|| {
            self.failure(
                self.file.stmt_spans.get(statement.0 as usize).copied(),
                BodyCheckFailureKind::MissingStablePropertyTarget,
            )
        })
    }

    /// The named object the resolver selected as the receiver of the `field` read `read`.
    fn backing_field_read_object(&self, read: ExprId) -> Option<crate::resolve::SingletonValue> {
        self.info
            .implicit_receiver_selections
            .get(&read)
            .and_then(|selected| selected.object_receiver.clone())
    }

    /// The named object the resolver selected as the receiver of the `field` write `statement`.
    pub(super) fn backing_field_write_object(
        &self,
        statement: StmtId,
    ) -> Option<crate::resolve::SingletonValue> {
        match self.info.stmt_lowers.get(&statement) {
            Some(StmtLowering::BackingFieldWrite {
                dispatch_receiver: Some(selected),
            }) => selected.object_receiver.clone(),
            _ => None,
        }
    }

    /// Materialize the instance that owns one already-selected backing field. The stable property
    /// owner fixes the receiver identity; this only translates that identity through the current
    /// callable/class capture frame. Top-level storage has no receiver.
    pub(super) fn backing_field_dispatch_receiver(
        &mut self,
        target: PropertyId,
        origin: OriginId,
        span: Option<Span>,
        object: Option<&crate::resolve::SingletonValue>,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        let declaration = self
            .index
            .property_declaration(target)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let Some(owner) = self
            .index
            .declaration_anchor(declaration)
            .and_then(|anchor| anchor.owner)
        else {
            return Ok(None);
        };
        let classifier = self
            .index
            .classifier_header(owner)
            .or_else(|| self.index.enclosing_classifier(declaration))
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let ty = ResolvedTy::new(Ty::obj_name(classifier.classifier))
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;

        self.materialize_classifier_dispatch_receiver(owner, ty, origin, span, true, object)?
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))
            .map(Some)
    }

    /// Translate one resolver-selected stable class-receiver identity through the current FIR
    /// body's exact receiver/capture frames. Returning `None` lets callers with a genuinely
    /// coordinate-only receiver use the ordinary depth path; callers such as backing fields require
    /// this identity to be materializable.
    ///
    /// `current_receiver` is the resolver's current-rung flag. An inherited member of the current
    /// instance may name a supertype, but a labeled enclosing `this` is a different value even when
    /// the current classifier extends that supertype.
    pub(super) fn materialize_classifier_dispatch_receiver(
        &mut self,
        owner: DeclarationId,
        ty: ResolvedTy,
        origin: OriginId,
        span: Option<Span>,
        current_receiver: bool,
        object: Option<&crate::resolve::SingletonValue>,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        let classifier = self
            .index
            .classifier_header(owner)
            .or_else(|| self.index.enclosing_classifier(owner))
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
        let current_storage_owner = self.current_storage_owner();
        // An inherited member is read through the current instance. That applies only when the
        // selected receiver is the current rung: `this@Outer` inside a subclass nested in `Outer`
        // is the enclosing instance, even though the subclass extends `Outer` (`objects/flist.kt`).
        // A superclass constructor's arguments cannot use the current instance either.
        let current_storage_is_owner = current_storage_owner.is_some_and(|current| {
            current == owner
                || current_receiver
                    && !self.constructor_prefix_capture_access
                    && self
                        .index
                        .classifier_hierarchy(current)
                        .is_some_and(|hierarchy| {
                            hierarchy
                                .iter()
                                .any(|entry| entry.classifier == classifier.classifier)
                        })
        });
        if current_storage_is_owner && self.body.local_callable().is_none() {
            let depth = self
                .receiver_frame()
                .dispatch_depth
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?;
            let receiver_ty = self.receiver_instance_type(current_storage_owner, ty, span)?;
            let value = self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::ImplicitReceiver {
                    current: depth == 0,
                    depth,
                },
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }

        // A named object enclosing this callable is its object value, not a captured receiver.
        if let Some(object) = object {
            let value = self.body.add_expr(FirExpr {
                origin,
                ty,
                kind: FirExprKind::SingletonValue {
                    classifier: object.classifier,
                },
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }

        if let Some(binding) = self.class_receivers.iter().copied().find(|binding| {
            binding.ty.get().non_null().kotlin_class_internal() == Some(classifier.classifier)
        }) {
            let kind = self.class_storage_read_kind(binding, origin)?;
            let receiver_ty = self.receiver_instance_type(
                binding
                    .enclosing_instance_owner
                    .map(|owner| owner.declaration),
                ty,
                span,
            )?;
            let value = self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind,
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }

        if let Some(source) = self.enclosing_storage_receiver_source(owner) {
            let receiver_ty = self.receiver_instance_type(Some(owner), ty, span)?;
            if let Some(span) = span {
                self.body.add_capture_use(span, "<this>");
            }
            self.body
                .add_implicit_receiver_capture(FirImplicitReceiverCapture {
                    origin,
                    enclosing_depth: source.enclosing_depth,
                    current: source.current,
                    depth: source.depth,
                    path: Box::new([]),
                    ty: receiver_ty,
                    receiver: self.enclosing_instance(owner),
                });
            let value = self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::CapturedImplicitReceiver {
                    enclosing_depth: source.enclosing_depth,
                    current: source.current,
                    depth: source.depth,
                    path: Box::new([]),
                },
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }

        Ok(None)
    }

    /// The stable property of the ENCLOSING classifier with this source name. An `init` block that
    /// assigns a deferred `val` is not inside that property's own body, so the enclosing-property
    /// coordinate does not apply: the target has to be looked up by name on the owner.
    pub(super) fn classifier_property_named(&self, name: &str) -> Option<PropertyId> {
        let owner = self
            .index
            .declaration_anchor(crate::fir::DeclarationId::from_raw(self.body.owner().raw()))
            .and_then(|anchor| anchor.owner)?;
        let header = self.index.declaration_header(owner)?;
        if header.kind != crate::fir::DeclarationKind::Classifier {
            return None;
        }
        (0..self.index.declaration_count()).find_map(|raw| {
            let declaration = crate::fir::DeclarationId::from_raw(raw as u32);
            let candidate = self.index.declaration_header(declaration)?;
            (candidate.owner == Some(owner)
                && candidate.kind == crate::fir::DeclarationKind::Property
                && self.index.declaration_name(declaration) == Some(name))
            .then(|| self.index.property_for_declaration(declaration))?
        })
    }

    pub(super) fn selected_enum_entry_property(
        &self,
        selected: crate::resolve::EnumEntryProperty,
    ) -> Option<PropertyId> {
        let owner = selected.owner?;
        if self.index.declaration_anchor(owner)?.kind != crate::fir::DeclarationKind::EnumEntry {
            return None;
        }
        let declaration = self.index.owned_declaration(
            owner,
            crate::fir::DeclarationKind::Property,
            selected.sibling,
        )?;
        self.index.property_for_declaration(declaration)
    }

    pub(super) fn implicit_receiver(
        &mut self,
        cause_expression: ExprId,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        let Some(selected) = self
            .info
            .implicit_receiver_selections
            .get(&cause_expression)
            .cloned()
        else {
            return Ok(None);
        };
        let cause = self.expression_origin(cause_expression)?;
        let mut receiver = self.materialize_implicit_receiver(
            cause,
            self.file.expr_span(cause_expression),
            &selected,
        )?;
        if let (Some(receiver), Some(owner)) = (
            receiver.as_mut(),
            self.info
                .narrowed_this_member
                .get(&cause_expression)
                .copied(),
        ) {
            let to = ResolvedTy::new(Ty::obj_name(owner)).map_err(|error| {
                self.failure(
                    self.file.expr_span(cause_expression),
                    BodyCheckFailureKind::UnpublishableType(error),
                )
            })?;
            receiver.conversion = Some(FirConversion {
                origin: cause,
                kind: super::arguments::checked_smart_cast(
                    self.body
                        .expr(receiver.value)
                        .expect("checked receiver expression")
                        .ty,
                    to,
                ),
            });
        }
        Ok(receiver)
    }

    pub(super) fn materialize_implicit_receiver(
        &mut self,
        cause: OriginId,
        span: Option<Span>,
        selected: &crate::resolve::ImplicitReceiverSelection,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        let mut projected = selected.clone();
        for projection in selected
            .construction_sites
            .iter()
            .rev()
            .filter(|projection| {
                self.construction_site_receiver_frames
                    .contains(&projection.declaration)
            })
        {
            let coordinate = projection
                .project(projected.receiver_depth)
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            projected.current = coordinate.current;
            projected.receiver_depth = coordinate.depth;
        }
        projected.construction_sites.clear();
        let selected = &projected;
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::ImplicitReceiver);
        crate::trace_compiler!(
            "fir",
            "materialize implicit receiver body={:?} origin={origin:?} selection={selected:?} owned_receivers={}",
            self.body.owner(),
            self.owned_receiver_count,
        );
        let selected_ty = ResolvedTy::new(selected.ty)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        if let Some(binding) = selected.context_binding.as_ref() {
            if matches!(
                binding.source,
                crate::resolve::ContextBindingSource::RequiredClassCapture { .. }
            ) {
                return self
                    .materialize_context_binding(span, cause, origin, &binding.name, binding.source)
                    .map(Some);
            }
        }
        if let Some((owner, field)) = self.class_context_storage(selected) {
            if let Some(receiver) = self.script_statement_receiver(cause, field) {
                return Ok(Some(receiver));
            }
            if let Some(receiver) =
                self.captured_class_context_read(origin, span, selected, owner, field)?
            {
                return Ok(Some(receiver));
            }
            let value = self.body.add_expr(FirExpr {
                origin,
                ty: selected_ty,
                kind: if self.constructor_prefix_capture_access {
                    FirExprKind::ConstructorContextRead {
                        owner,
                        parameter: field,
                    }
                } else {
                    FirExprKind::ClassStorageRead { owner, field }
                },
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }
        if let Some(crate::resolve::ContextBinding { name, source, .. }) = selected
            .context_binding
            .as_ref()
            .filter(|binding| binding.name != "this")
        {
            return self
                .materialize_context_binding(span, origin, origin, name, *source)
                .map(Some);
        }
        if let Some(receiver) = self.materialize_selected_singleton(span, origin, selected)? {
            return Ok(Some(receiver));
        }
        if !selected.current {
            if let Some(receiver) = self.local_class_enclosing_receiver(origin, selected)? {
                return Ok(Some(receiver));
            }
        }
        if let Some(owner) = selected.classifier {
            if let Some(receiver) = self.materialize_classifier_dispatch_receiver(
                owner,
                selected_ty,
                origin,
                span,
                selected.current,
                selected.object_receiver.as_ref(),
            )? {
                return Ok(Some(receiver));
            }
        }
        let depth = u32::try_from(selected.receiver_depth)
            .map_err(|_| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        if self.body.local_callable().is_some()
            && selected.receiver_depth >= self.owned_receiver_count as usize
        {
            let (enclosing_depth, captured_depth, path, receiver) = self
                .enclosing_receiver_capture(selected.receiver_depth)
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            let receiver_ty = self.receiver_instance_type(
                receiver.enclosing_owner().map(|owner| owner.declaration),
                selected_ty,
                span,
            )?;
            if let Some(span) = span {
                self.body.add_capture_use(span, "<this>");
            }
            self.body
                .add_implicit_receiver_capture(FirImplicitReceiverCapture {
                    origin,
                    enclosing_depth,
                    current: captured_depth == 0,
                    depth: captured_depth,
                    path: path.clone(),
                    ty: receiver_ty,
                    receiver,
                });
            let value = self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::CapturedImplicitReceiver {
                    enclosing_depth,
                    current: captured_depth == 0,
                    depth: captured_depth,
                    path,
                },
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }
        if let Some(path) = self.enclosing_receiver_path(selected) {
            let owner = self
                .path_instance_owner(&path, span)
                .ok()
                .map(|owner| owner.declaration);
            let receiver_ty = self.receiver_instance_type(owner, selected_ty, span)?;
            let value = self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::EnclosingReceiver { path },
            });
            return Ok(Some(FirReceiver {
                value,
                conversion: None,
            }));
        }
        let ty = ResolvedTy::new(selected.ty)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let frame = self.receiver_frame();
        let dispatch_owner = (frame.dispatch_depth == Some(depth))
            .then_some(frame.dispatch_owner)
            .flatten();
        let ty = self.receiver_instance_type(dispatch_owner, ty, span)?;
        let value = self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::ImplicitReceiver {
                current: selected.current,
                depth,
            },
        });
        Ok(Some(FirReceiver {
            value,
            conversion: None,
        }))
    }

    /// The singleton value the resolver selected for an implicit receiver, read as the object
    /// instance rather than through a receiver slot or capture.
    fn materialize_selected_singleton(
        &mut self,
        span: Option<Span>,
        origin: OriginId,
        selected: &crate::resolve::ImplicitReceiverSelection,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        let Some(singleton) = selected.singleton.as_ref() else {
            return Ok(None);
        };
        let ty = ResolvedTy::new(selected.ty)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let value = self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::SingletonValue {
                classifier: singleton.classifier,
            },
        });
        Ok(Some(FirReceiver {
            value,
            conversion: None,
        }))
    }

    /// Materialize the resolver-selected enclosing instance used by a constructor delegation.
    ///
    /// A module classifier selection already carries its stable declaration identity. Constructor
    /// prefixes must consume that identity exactly: the current instance does not exist yet, and a
    /// numeric receiver coordinate must not be allowed to reinterpret the selected classifier when
    /// its exact capture or enclosing path is unavailable. Dependency classifiers have no module
    /// declaration identity and retain the ordinary coordinate-only materialization path.
    pub(super) fn materialize_constructor_prefix_receiver(
        &mut self,
        cause: OriginId,
        span: Option<Span>,
        selected: &crate::resolve::ImplicitReceiverSelection,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        if !self.constructor_prefix_capture_access {
            return Err(self.failure(span, BodyCheckFailureKind::MissingStableCallTarget));
        }
        let Some(owner) = selected.classifier else {
            return self.materialize_implicit_receiver(cause, span, selected);
        };
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::ImplicitReceiver);
        let selected_ty = ResolvedTy::new(selected.ty)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        if let Some(receiver) = self.materialize_selected_singleton(span, origin, selected)? {
            return Ok(Some(receiver));
        }
        // `current` describes the receiver at the construction site. Inside an anonymous/local
        // classifier's constructor that same value is a captured prefix parameter, so consult the
        // declaration-owned capture ledger before interpreting the construction-site flag in this
        // rebuilt body.
        if let Some(receiver) = self.local_class_enclosing_receiver(origin, selected)? {
            return Ok(Some(receiver));
        }
        if let Some(receiver) = self.materialize_classifier_dispatch_receiver(
            owner,
            selected_ty,
            origin,
            span,
            selected.current,
            selected.object_receiver.as_ref(),
        )? {
            return Ok(Some(receiver));
        }
        // An ordinary `inner` classifier owns no capture field for its enclosing instance. Its
        // selected classifier identity is nevertheless enough to validate the exact declaration
        // path from the class being constructed; publish that stable path rather than falling
        // back to the receiver-tower coordinate.
        let Some(path) = self.enclosing_receiver_path(selected) else {
            return Ok(None);
        };
        let value = self.body.add_expr(FirExpr {
            origin,
            ty: selected_ty,
            kind: FirExprKind::EnclosingReceiver { path },
        });
        Ok(Some(FirReceiver {
            value,
            conversion: None,
        }))
    }

    /// A script statement, and a lambda or local function within one, reads the implicit receiver
    /// `ordinal` from the constructor parameter that initializes its field, as kotlinc does.
    /// Elsewhere the script reads the field.
    fn script_statement_receiver(&mut self, cause: OriginId, ordinal: u32) -> Option<FirReceiver> {
        let (enclosing_depth, binding) =
            self.binding_source_at_shadow_depth(&super::script_receiver_binding(ordinal), 0)?;
        let origin = self
            .origins
            .synthetic(cause, SyntheticOriginKind::ScriptReceiver);
        Some(self.bound_receiver(origin, enclosing_depth, binding))
    }

    /// A class context read in a lambda or local function that does not own the class instance
    /// reads the field through the instance it captures.
    fn captured_class_context_read(
        &mut self,
        origin: OriginId,
        span: Option<Span>,
        selected: &crate::resolve::ImplicitReceiverSelection,
        owner: DeclarationId,
        field: u32,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        if self.body.local_callable().is_none()
            || selected.receiver_depth < self.owned_receiver_count as usize
        {
            return Ok(None);
        }
        let contexts = self
            .index
            .classifier_header(owner)
            .map_or(0, |classifier| classifier.context_parameters.len());
        // The class instance is the receiver just outside its contexts.
        let instance_depth = contexts
            .checked_sub(field as usize)
            .and_then(|outside| selected.receiver_depth.checked_sub(outside))
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let (enclosing_depth, captured_depth, path, captured) = self
            .enclosing_receiver_capture(instance_depth)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
        let instance_ty = ResolvedTy::new(Ty::obj_name(
            self.index
                .classifier_header(owner)
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStableCallTarget))?
                .classifier,
        ))
        .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        if let Some(span) = span {
            self.body.add_capture_use(span, "<this>");
        }
        self.body
            .add_implicit_receiver_capture(FirImplicitReceiverCapture {
                origin,
                enclosing_depth,
                current: captured_depth == 0,
                depth: captured_depth,
                path: path.clone(),
                ty: instance_ty,
                receiver: captured,
            });
        let receiver = self.body.add_expr(FirExpr {
            origin,
            ty: instance_ty,
            kind: FirExprKind::CapturedImplicitReceiver {
                enclosing_depth,
                current: captured_depth == 0,
                depth: captured_depth,
                path,
            },
        });
        let selected_ty = ResolvedTy::new(selected.ty)
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
        let value = self.body.add_expr(FirExpr {
            origin,
            ty: selected_ty,
            kind: FirExprKind::CapturedClassStorageRead {
                owner,
                receiver,
                path: Box::new([]),
                field,
                shared_cell: false,
            },
        });
        Ok(Some(FirReceiver {
            value,
            conversion: None,
        }))
    }

    /// A receiver held in a lexical binding, captured when it belongs to an enclosing body.
    fn bound_receiver(
        &mut self,
        origin: OriginId,
        enclosing_depth: Option<u32>,
        binding: LocalBinding,
    ) -> FirReceiver {
        let kind = if let Some(enclosing_depth) = enclosing_depth {
            self.body.add_capture(FirCapture {
                origin,
                enclosing_depth,
                source: FirCaptureSource::Value(binding.value),
                ty: binding.ty,
                shared_cell: false,
            });
            FirExprKind::CapturedValueRead {
                enclosing_depth,
                source: binding.value,
            }
        } else {
            FirExprKind::ValueRead(binding.value)
        };
        let value = self.body.add_expr(FirExpr {
            origin,
            ty: binding.ty,
            kind,
        });
        FirReceiver {
            value,
            conversion: None,
        }
    }

    fn class_context_storage(
        &self,
        selected: &crate::resolve::ImplicitReceiverSelection,
    ) -> Option<(DeclarationId, u32)> {
        let owner = self.current_storage_owner()?;
        let classifier = self.index.classifier_header(owner)?;
        if classifier.context_parameters.is_empty() {
            return None;
        }
        let declaration = DeclarationId::from_raw(self.body.owner().raw());
        let direct_receivers = usize::from(self.index.enclosing_classifier(declaration).is_some())
            .checked_add(self.body.context_receiver_types().len())?
            .checked_add(usize::from(self.body.receiver_type().is_some()))?;
        let reverse_ordinal = selected.receiver_depth.checked_sub(direct_receivers)?;
        let ordinal = classifier
            .context_parameters
            .len()
            .checked_sub(reverse_ordinal.checked_add(1)?)?;
        let parameter = classifier.context_parameters.get(ordinal)?;
        (parameter.ty.get() == selected.ty).then(|| {
            (
                owner,
                u32::try_from(ordinal).expect("too many classifier context parameters"),
            )
        })
    }

    pub(super) fn source_property_read(
        &mut self,
        expression: ExprId,
        receiver: Option<ExprId>,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        // kotlinc reads `a::p.name` as the declaration's name: the reference is never created.
        if let Some(read) = self.info.generated_class_names.name_reads.get(&expression) {
            let read = read.clone();
            return self.reference_name_read(expression, read).map(Some);
        }
        let selected = self.info.expr_lowers.get(&expression).cloned();
        let resolved_member = self.info.resolved_member(expression).cloned();
        self.source_property_read_selected(expression, receiver, selected, resolved_member)
    }

    pub(super) fn source_property_read_selected(
        &mut self,
        expression: ExprId,
        receiver: Option<ExprId>,
        selected: Option<ExprLowering>,
        resolved_member: Option<crate::symbol_resolver::ResolvedMember>,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        if let Some(ExprLowering::ClassifierPropertyRead { owner, property }) = &selected {
            let property = match property.operation {
                crate::libraries::ImplicitClassifierProperty::EnumEntries => {
                    FirClassifierProperty::EnumEntries
                }
            };
            return Ok(Some(FirExprKind::ClassifierPropertyRead {
                owner: *owner,
                property,
            }));
        }
        if let Some(ExprLowering::EnumEntryPropertyRead { property }) = selected.as_ref() {
            let span = self.file.expr_span(expression);
            let target = self
                .selected_enum_entry_property(*property)
                .ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
                })?;
            let dispatch_receiver = self
                .implicit_receiver(expression)?
                .ok_or_else(|| self.failure(span, BodyCheckFailureKind::UnsupportedCallShape))?;
            return Ok(Some(FirExprKind::PropertyRead {
                target: FirPropertyTarget::of_module(target),
                dispatch_receiver: Some(dispatch_receiver),
                extension_receiver: None,
                context_arguments: Box::new([]),
                substitutions: Box::new([]),
                delegated_forwarder: None,
            }));
        }
        let (
            declaration,
            external,
            dispatch_receiver,
            mut extension_receiver,
            context_args,
            substitutions,
        ): SelectedPropertyRead = match selected {
            Some(ExprLowering::TopLevelPropertyGet(access)) => {
                if access.property.getter.compiler_intrinsic
                    == Some(crate::libraries::CompilerIntrinsic::CoroutineContext)
                {
                    let result = ResolvedTy::new(access.property.ty).map_err(|error| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::UnpublishableType(error),
                        )
                    })?;
                    return Ok(Some(FirExprKind::Call(FirCall {
                        target: FirCallTarget::Intrinsic {
                            operation: FirIntrinsic::CoroutineContext,
                            receiver: None,
                            parameters: Box::new([]),
                            result,
                        },
                        dispatch_receiver: None,
                        extension_receiver: None,
                        parameter_types: Box::new([]),
                        arguments: Box::new([]),
                        substitutions: Box::new([]),
                        delegated_forwarder: None,
                    })));
                }
                let singleton_dispatch = access.property.getter.singleton_dispatch.as_deref();
                let external = access
                    .property
                    .getter
                    .external_property_identity
                    .map(|property| ExternalPropertyTarget {
                        declaring_receiver: None,
                        property,
                        receiver: singleton_dispatch.map(|singleton| singleton.ty()),
                        parameters: access.property.getter.params.clone(),
                        result: access.property.ty,
                        extension_receiver_parameter: None,
                        metadata_constant_read: access.property.metadata_constant_read,
                        semantic_role: access.property.getter.semantic_role,
                    });
                let dispatch_receiver = singleton_dispatch
                    .map(|singleton| self.singleton_call_receiver(expression, singleton))
                    .transpose()?;
                (
                    access.property.stable_declaration,
                    external,
                    dispatch_receiver,
                    None,
                    access.context_args,
                    Box::new([]),
                )
            }
            Some(ExprLowering::MemberPropertyRead {
                mut stable_declaration,
                source_member,
                accessor,
                owner,
                ref name,
                declaration_ty,
                context_access,
                compiler_intrinsic: _,
                owner_storage,
                metadata_constant_read,
                ..
            }) => {
                // A classifier-qualified companion property has a syntactic qualifier but no
                // runtime value receiver there. Resolution records the exact companion
                // singleton as an implicit receiver on the whole access; consume that semantic
                // selection before considering the source receiver expression.
                let selected_implicit = self
                    .info
                    .implicit_receiver_selections
                    .contains_key(&expression);
                let dispatch_receiver = if selected_implicit {
                    self.implicit_receiver(expression)?
                } else {
                    receiver
                        .map(|receiver| self.explicit_dispatch_receiver(receiver))
                        .transpose()?
                };
                let Some(dispatch_receiver) = dispatch_receiver else {
                    return Ok(None);
                };
                let dispatch_receiver = self.unnarrowed_receiver(expression, dispatch_receiver)?;
                if stable_declaration.is_none() {
                    stable_declaration = source_member
                        .and_then(|source| {
                            self.session
                                .active_source
                                .as_ref()?
                                .source_member_declaration(self.file, self.index, source)
                        })
                        .or_else(|| {
                            super::redeclared_members::redeclared_member_property(
                                self.index,
                                self.source.raw(),
                                owner,
                                name,
                                context_access
                                    .as_ref()
                                    .map_or(0, |access| access.context_args.len()),
                            )
                        });
                }
                // The role is the selected property declaration's. The resolved member is the
                // call-facing view of the same getter and need not repeat the declaration's facts.
                let external = stable_declaration
                    .is_none()
                    .then(|| {
                        resolved_member
                            .as_ref()
                            .and_then(|selected| {
                                selected.member.external_property_identity.map(|property| {
                                    ExternalPropertyTarget {
                                        declaring_receiver: selected.declaring_receiver,
                                        property,
                                        receiver: Some(selected.receiver),
                                        parameters: selected.member.params.clone(),
                                        result: selected.ret,
                                        extension_receiver_parameter: None,
                                        metadata_constant_read,
                                        semantic_role: accessor
                                            .as_ref()
                                            .map_or(selected.member.semantic_role, |accessor| {
                                                accessor.semantic_role
                                            }),
                                    }
                                })
                            })
                            .or_else(|| {
                                let accessor = accessor.as_ref()?;
                                let identity = accessor.external_property_identity?;
                                // The bare member can be selected on a smart-cast receiver whose
                                // underlying value still has its declared type. The getter frame
                                // must describe the checked receiver passed to it.
                                let receiver_ty =
                                    match dispatch_receiver.conversion.map(|cast| cast.kind) {
                                        Some(FirConversionKind::SmartCast { to, .. }) => to.get(),
                                        _ => self
                                            .info
                                            .implicit_receiver_selections
                                            .get(&expression)
                                            .map(|receiver| receiver.ty)
                                            .or_else(|| {
                                                receiver
                                                    .map(|receiver| self.info.semantic_ty(receiver))
                                            })?,
                                    };
                                Some(ExternalPropertyTarget {
                                    declaring_receiver: None,
                                    property: identity,
                                    receiver: Some(receiver_ty),
                                    parameters: accessor.params.clone(),
                                    result: declaration_ty,
                                    extension_receiver_parameter: None,
                                    metadata_constant_read,
                                    semantic_role: accessor.semantic_role,
                                })
                            })
                    })
                    .flatten();
                if owner_storage {
                    // The owner reads its explicit backing field itself, typed as the field.
                    let target = stable_declaration
                        .and_then(|declaration| self.index.property_for_declaration(declaration))
                        .ok_or_else(|| {
                            self.failure(
                                self.file.expr_span(expression),
                                BodyCheckFailureKind::MissingStablePropertyTarget,
                            )
                        })?;
                    return Ok(Some(FirExprKind::BackingFieldRead {
                        target,
                        dispatch_receiver: Some(dispatch_receiver),
                    }));
                }
                if stable_declaration.is_none() && external.is_none() {
                    let mut getter = resolved_member.clone().ok_or_else(|| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::MissingStableCallTarget,
                        )
                    })?;
                    getter.context_args = context_access
                        .as_ref()
                        .map(|access| {
                            access
                                .context_args
                                .iter()
                                .cloned()
                                .map(Some)
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    return self
                        .selected_member_call_with_receiver(
                            expression,
                            &[],
                            &getter,
                            dispatch_receiver,
                        )
                        .map(Some);
                }
                (
                    stable_declaration,
                    external,
                    Some(dispatch_receiver),
                    None,
                    context_access.map_or_else(Vec::new, |access| access.context_args),
                    Box::new([]),
                )
            }
            Some(ExprLowering::ExtensionPropertyGet { access }) => {
                let extension_receiver = match receiver {
                    Some(receiver) => FirReceiver {
                        value: self.expression(receiver)?,
                        conversion: None,
                    },
                    None => {
                        let Some(receiver) = self.implicit_receiver(expression)? else {
                            return Ok(None);
                        };
                        receiver
                    }
                };
                if access.property.getter.compiler_intrinsic
                    == Some(crate::libraries::CompilerIntrinsic::CharCode)
                {
                    // A getter declared `inline` is realized here in place of the call kotlinc
                    // inlines, so its result ends an inlined call.
                    let mut cause = self.expression_origin(expression)?;
                    if access.property.getter.inline != crate::libraries::InlineKind::None {
                        cause = self
                            .origins
                            .synthetic(cause, SyntheticOriginKind::InlinedCall);
                        self.body.record_inlined_call_conversion(cause);
                    }
                    let target = ResolvedTy::new(access.property.ty).map_err(|error| {
                        self.failure(
                            self.file.expr_span(expression),
                            BodyCheckFailureKind::UnpublishableType(error),
                        )
                    })?;
                    return Ok(Some(FirExprKind::ImplicitConversion {
                        value: extension_receiver.value,
                        conversion: FirConversion {
                            origin: cause,
                            kind: FirConversionKind::NumericConversion { to: target },
                        },
                    }));
                }
                let context_count = access
                    .property
                    .context_count
                    .min(access.property.getter.params.len());
                let singleton_dispatch = access.property.getter.singleton_dispatch.as_deref();
                let mut parameters = access.property.getter.params.clone();
                let extension_receiver_parameter =
                    singleton_dispatch.and_then(|_| u32::try_from(context_count).ok());
                if singleton_dispatch.is_none() && context_count < parameters.len() {
                    parameters.remove(context_count);
                }
                let external = access
                    .property
                    .getter
                    .external_property_identity
                    .map(|property| ExternalPropertyTarget {
                        declaring_receiver: None,
                        property,
                        receiver: singleton_dispatch
                            .map_or(access.property.receiver, |singleton| Some(singleton.ty())),
                        parameters,
                        result: access.property.ty,
                        extension_receiver_parameter,

                        metadata_constant_read: false,
                        semantic_role: access.property.getter.semantic_role,
                    });
                // An extension imported from an object is still a MEMBER extension: the
                // selected getter carries its exact singleton dispatch declaration. Preserve
                // that receiver in FIR just as selected extension calls do.
                let dispatch_receiver = access
                    .property
                    .getter
                    .singleton_dispatch
                    .as_deref()
                    .map(|singleton| self.singleton_call_receiver(expression, singleton))
                    .transpose()?;
                let declaration = access.property.stable_declaration;
                let substitutions = self.selected_property_substitutions(
                    expression,
                    declaration,
                    &access.property,
                    false,
                )?;
                (
                    declaration,
                    external,
                    dispatch_receiver,
                    Some(extension_receiver),
                    access.context_args,
                    substitutions,
                )
            }
            Some(ExprLowering::MemberExtensionPropertyRead {
                stable_declaration,
                getter,
                dispatch_receiver,
                context_args,
                type_arguments,
                ty,
                ..
            }) => {
                let cause = self.expression_origin(expression)?;
                let Some(dispatch_receiver) = self.materialize_implicit_receiver(
                    cause,
                    self.file.expr_span(expression),
                    &dispatch_receiver,
                )?
                else {
                    return Ok(None);
                };
                let extension_receiver = match receiver {
                    Some(receiver) => FirReceiver {
                        value: self.expression(receiver)?,
                        conversion: None,
                    },
                    None => {
                        let Some(receiver) = self.implicit_receiver(expression)? else {
                            return Ok(None);
                        };
                        receiver
                    }
                };
                let external_getter = getter.as_ref().and_then(|getter| getter.external_identity);
                let external = getter.and_then(|getter| {
                    getter
                        .external_property_identity
                        .map(|property| ExternalPropertyTarget {
                            declaring_receiver: None,
                            property,
                            receiver: Some(Ty::obj_name(getter.owner)),
                            // The selected parameters and result, specialized by the arguments
                            // selection bound, as the emitted declaration is instantiated.
                            parameters: match (
                                getter.generic_sig.as_deref(),
                                type_arguments.as_deref(),
                            ) {
                                (Some(generic), Some(selected)) => {
                                    let bindings = selected
                                        .materialized_arguments()
                                        .filter_map(|(ordinal, argument)| {
                                            generic.formals.get(ordinal).map(|formal| {
                                                (crate::types::TyParamName::new(formal), argument)
                                            })
                                        })
                                        .collect::<crate::symbol_resolver::GSigBinds>();
                                    getter
                                        .params
                                        .iter()
                                        .map(|parameter| {
                                            crate::symbol_resolver::ty_subst(*parameter, &bindings)
                                        })
                                        .collect()
                                }
                                _ => getter.params.clone(),
                            },
                            result: ty,
                            extension_receiver_parameter: Some(
                                u32::try_from(context_args.len())
                                    .expect("FIR parameter ordinals fit in u32"),
                            ),

                            metadata_constant_read: false,
                            semantic_role: getter.semantic_role,
                        })
                });
                let substitutions = self.member_extension_substitutions(
                    expression,
                    stable_declaration,
                    external_getter,
                    type_arguments.as_deref(),
                )?;
                (
                    stable_declaration,
                    external,
                    Some(dispatch_receiver),
                    Some(extension_receiver),
                    context_args,
                    substitutions,
                )
            }
            Some(ExprLowering::AssociatedPropertyRead {
                stable_declaration,
                external_identity,
                singleton_dispatch,
                owner,
                ref name,
                metadata_constant_read,
                ..
            }) => {
                let ty = self.info.semantic_ty(expression);
                let stable_declaration = stable_declaration.or_else(|| {
                    super::redeclared_members::redeclared_member_property(
                        self.index,
                        self.source.raw(),
                        owner,
                        name,
                        0,
                    )
                });
                let dispatch_receiver = singleton_dispatch
                    .as_ref()
                    .map(|singleton| {
                        self.singleton_call_receiver(
                            expression,
                            &crate::libraries::SingletonDispatch {
                                classifier: singleton.classifier,
                            },
                        )
                    })
                    .transpose()?;
                (
                    stable_declaration,
                    if stable_declaration.is_some() {
                        None
                    } else {
                        external_identity.map(|property| ExternalPropertyTarget {
                            declaring_receiver: None,
                            property,
                            receiver: singleton_dispatch
                                .as_ref()
                                .map(|singleton| Ty::obj_name(singleton.classifier)),
                            parameters: Vec::new(),
                            result: ty,
                            extension_receiver_parameter: None,
                            metadata_constant_read,
                            semantic_role: None,
                        })
                    },
                    dispatch_receiver,
                    None,
                    Vec::new(),
                    Box::new([]),
                )
            }
            None => {
                crate::trace_compiler!(
                    "fir",
                    "property read at {:?} has no selected lowering",
                    self.file.expr_span(expression),
                );
                return Ok(None);
            }
            Some(
                ExprLowering::ConstructorCaptures(_)
                | ExprLowering::BuiltinUnaryCall { .. }
                | ExprLowering::RuntimeTypeTest { .. }
                | ExprLowering::RuntimeCast { .. }
                | ExprLowering::ExtensionFunctionBinding { .. }
                | ExprLowering::PluginExpression(_)
                | ExprLowering::ClassStorageRead(_)
                | ExprLowering::EnumEntryStorageRead { .. }
                | ExprLowering::EnumEntryPropertyRead { .. }
                | ExprLowering::BackingFieldRead { .. }
                | ExprLowering::ImplicitPropertyIncDec(_)
                | ExprLowering::TopLevelPropertyIncDec(_)
                | ExprLowering::LateinitInitialized { .. }
                | ExprLowering::LocalFunction { .. }
                | ExprLowering::AdaptedLocalFunctionRef { .. }
                | ExprLowering::ConstructorRef { .. }
                | ExprLowering::TopLevelFunctionRef(_)
                | ExprLowering::CallableReference { .. }
                | ExprLowering::AdaptedCallableReference { .. }
                | ExprLowering::FunctionInvokeReference { .. }
                | ExprLowering::AdaptedRef { .. }
                | ExprLowering::SamConstructorReference { .. }
                | ExprLowering::UnavailableCallableReference { .. }
                | ExprLowering::Unavailable { .. }
                | ExprLowering::Erased
                | ExprLowering::IncDecAccessOperands(_)
                | ExprLowering::CompilerSynthetic(_)
                | ExprLowering::SamConstructor { .. }
                | ExprLowering::Lambda(_)
                | ExprLowering::SingletonValue(_)
                | ExprLowering::ClassifierPropertyRead { .. }
                | ExprLowering::LabeledThisInner
                | ExprLowering::LabeledThisDispatch
                | ExprLowering::IntrinsicProperty(_)
                | ExprLowering::Invoke { .. }
                | ExprLowering::SafePropertyInvoke { .. }
                | ExprLowering::ClassLiteral { .. }
                | ExprLowering::ReceiverFnInvoke { .. },
            ) => {
                crate::trace_compiler!(
                    "fir",
                    "property read at {:?} selected {:?}, which has no checked FIR form",
                    self.file.expr_span(expression),
                    self.info.expr_lowers.get(&expression),
                );
                return Ok(None);
            }
        };
        let cause = self.expression_origin(expression)?;
        let declared_extension_receiver = declaration
            .and_then(|declaration| self.index.property_for_declaration(declaration))
            .and_then(|property| self.index.property(property))
            .and_then(|property| property.extension_receiver)
            .map(ResolvedTy::get);
        if let (Some(receiver), Some(target)) =
            (extension_receiver.as_mut(), declared_extension_receiver)
        {
            receiver.conversion = self.receiver_conversion(
                expression,
                cause,
                *receiver,
                Some(crate::types::stored_value_ty(target)),
            )?;
        }
        let context_arguments = self.property_context_arguments(
            self.file.expr_span(expression),
            cause,
            declaration,
            &context_args,
        )?;
        let target =
            self.property_target(expression, declaration, external, false, &substitutions)?;
        Ok(Some(FirExprKind::PropertyRead {
            target,
            dispatch_receiver,
            extension_receiver,
            context_arguments,
            substitutions,
            delegated_forwarder: None,
        }))
    }

    /// Publish the declaration type arguments already fixed by extension-property selection.
    /// The selected property carries its specialized receiver/result while its generic signature
    /// retains the declaration templates; matching those shapes only serializes the resolver's
    /// decision into stable FIR and performs no new candidate selection. A dependency property has
    /// no module `declaration`; its accessor's provider identity names its formals instead.
    fn selected_property_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        selected: &crate::libraries::PropertyInfo,
        setter: bool,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let accessor = if setter {
            let Some(setter) = selected.setter.as_ref() else {
                return Ok(Box::new([]));
            };
            setter
        } else {
            &selected.getter
        };
        self.selected_accessor_substitutions(
            expression,
            declaration,
            accessor,
            selected.receiver,
            selected.ty,
            setter,
        )
    }

    /// Type arguments of a selected getter, recovered from its generic signature and the receiver
    /// and result the reference or read already specialized. A callable reference has no selected
    /// generic-call record, so this reconstructs the same substitutions a property read publishes.
    pub(super) fn selected_getter_substitutions(
        &self,
        expression: ExprId,
        declaration: DeclarationId,
        getter: &crate::libraries::LibraryCallable,
        selected_receiver: Option<Ty>,
        selected_type: Ty,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        self.selected_accessor_substitutions(
            expression,
            Some(declaration),
            getter,
            selected_receiver,
            selected_type,
            false,
        )
    }

    pub(super) fn selected_accessor_substitutions(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        accessor: &crate::libraries::LibraryCallable,
        selected_receiver: Option<Ty>,
        selected_type: Ty,
        setter: bool,
    ) -> Result<Box<[FirTypeSubstitution]>, BodyCheckFailure> {
        let Some(generic) = accessor.generic_sig.as_deref() else {
            return Ok(Box::new([]));
        };
        // Kotlin admits a reified formal only on an inline accessor, and no provider records which
        // formals of an inline dependency accessor are reified; its read binds none here.
        if declaration.is_none() && accessor.inline.can_inline() {
            return Ok(Box::new([]));
        }
        let mut bindings = crate::symbol_resolver::GSigBinds::default();
        if let (Some(declared), Some(actual)) = (generic.receiver, selected_receiver) {
            crate::symbol_resolver::unify_inferred_ty(declared, actual, &mut bindings);
        }
        let specialized = if setter {
            generic.params.last().copied()
        } else {
            Some(generic.ret)
        };
        let Some(specialized) = specialized else {
            return Err(self.failure(
                self.file.expr_span(expression),
                BodyCheckFailureKind::MissingStablePropertyTarget,
            ));
        };
        crate::symbol_resolver::unify_inferred_ty(specialized, selected_type, &mut bindings);
        generic
            .formals
            .iter()
            .enumerate()
            .filter_map(|(ordinal, formal)| {
                bindings
                    .get(formal.as_str())
                    .copied()
                    .map(|value| (ordinal, value))
            })
            .map(|(ordinal, value)| {
                let ordinal = u32::try_from(ordinal).map_err(|_| {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::UnsupportedCallShape,
                    )
                })?;
                let missing_target = || {
                    self.failure(
                        self.file.expr_span(expression),
                        BodyCheckFailureKind::MissingStablePropertyTarget,
                    )
                };
                let external = accessor.external_identity.map(|callable| {
                    crate::fir::FirTypeParameterRef::External { callable, ordinal }
                });
                let (parameter, reified) = match declaration {
                    Some(declaration) => {
                        let parameter = self
                            .index
                            .type_parameter(declaration, ordinal)
                            .ok_or_else(missing_target)?;
                        let header = self
                            .index
                            .type_parameter_header(parameter)
                            .ok_or_else(missing_target)?;
                        (
                            external.unwrap_or_else(|| parameter.into()),
                            header.flags.is_reified(),
                        )
                    }
                    // A non-inline dependency accessor: its provider identity names the formal,
                    // which cannot be reified.
                    None => (external.ok_or_else(missing_target)?, false),
                };
                let value = self.resolved_type(
                    self.file.expr_span(expression).ok_or_else(|| {
                        self.failure(None, BodyCheckFailureKind::MissingSourceSpan)
                    })?,
                    value,
                )?;
                Ok(FirTypeSubstitution {
                    parameter,
                    reified,
                    value,
                    reified_runtime: self.reified_substitution_runtime(reified, value, None),
                    additional_bounds: Box::new([]),
                })
            })
            .collect::<Result<Vec<_>, BodyCheckFailure>>()
            .map(Vec::into_boxed_slice)
    }

    /// Record an inline accessor and the names of its already-checked type arguments.
    /// Expansion reads this record and does not ask the index whether the accessor is inline.
    pub(super) fn inline_accessor_splice(
        &self,
        span: Option<Span>,
        declaration: DeclarationId,
        setter: bool,
        substitutions: &[FirTypeSubstitution],
    ) -> Result<Option<Box<crate::fir::FirInlineAccessorSplice>>, BodyCheckFailure> {
        let Some(accessor) = self.index.owned_declaration(
            declaration,
            crate::fir::DeclarationKind::Accessor,
            u32::from(setter),
        ) else {
            return Ok(None);
        };
        let callable = self
            .index
            .callable_for_declaration(accessor)
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        if !callable.is_inline() {
            return Ok(None);
        }
        let mut recorded = Vec::with_capacity(substitutions.len());
        for substitution in substitutions {
            let crate::fir::FirTypeParameterRef::Module(parameter) = substitution.parameter else {
                return Err(self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget));
            };
            let name = self
                .index
                .type_parameter_semantic_name(parameter)
                .ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
                })?;
            let header = self.index.type_parameter_header(parameter).ok_or_else(|| {
                self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
            })?;
            recorded.push(crate::fir::FirInlineTypeSubstitution {
                name: Box::from(name),
                reified: header.flags.is_reified(),
                value: substitution.value,
            });
        }
        Ok(Some(Box::new(crate::fir::FirInlineAccessorSplice {
            accessor,
            callable: callable.id,
            substitutions: recorded.into_boxed_slice(),
        })))
    }

    fn property_target(
        &self,
        expression: ExprId,
        declaration: Option<DeclarationId>,
        external: Option<ExternalPropertyTarget>,
        setter: bool,
        substitutions: &[FirTypeSubstitution],
    ) -> Result<FirPropertyTarget, BodyCheckFailure> {
        self.property_target_at(
            self.file.expr_span(expression),
            declaration,
            external,
            setter,
            substitutions,
        )
    }

    pub(super) fn property_target_at(
        &self,
        span: Option<Span>,
        declaration: Option<DeclarationId>,
        external: Option<ExternalPropertyTarget>,
        setter: bool,
        substitutions: &[FirTypeSubstitution],
    ) -> Result<FirPropertyTarget, BodyCheckFailure> {
        if let Some(declaration) = declaration {
            let property = self
                .index
                .property_for_declaration(declaration)
                .ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
                })?;
            let inline_splice =
                self.inline_accessor_splice(span, declaration, setter, substitutions)?;
            return Ok(FirPropertyTarget::Module {
                property,
                inline_splice,
            });
        }
        let ExternalPropertyTarget {
            declaring_receiver,
            property,
            receiver,
            parameters,
            result,
            extension_receiver_parameter,
            metadata_constant_read,
            semantic_role,
        } = external
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let resolved = |ty| {
            ResolvedTy::new(ty)
                .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))
        };
        Ok(FirPropertyTarget::External {
            dispatch_type: declaring_receiver.or(receiver).map(resolved).transpose()?,
            property,
            receiver: receiver.map(resolved).transpose()?,
            parameters: parameters
                .into_iter()
                .map(resolved)
                .collect::<Result<Vec<_>, _>>()?
                .into_boxed_slice(),
            result: resolved(result)?,
            extension_receiver_parameter,
            metadata_constant_read,
            semantic_role,
            dispatch: crate::fir::FirPropertyDispatch::Ordinary,
        })
    }

    /// `c++` / `c--` where `c` is a MEMBER property reached through an implicit receiver. The
    /// checker recorded the write target in `StmtLowering::ImplicitPropertyWrite`; this reads that
    /// property, applies the increment, and writes it back. Statement position discards the value,
    /// but prefix form still preserves its observable second getter invocation.
    ///
    /// `None` when the statement is not an implicit-property increment, so the caller keeps its own
    /// diagnosis rather than reporting a property failure for a genuinely unknown local.
    pub(super) fn implicit_property_inc_dec(
        &mut self,
        statement: StmtId,
        dec: bool,
        prefix: bool,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        let selected = self.info.stmt_lowers.get(&statement).cloned();
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        let cause = self.statement_origin(statement)?;
        let target = match selected {
            Some(StmtLowering::ImplicitPropertyWrite(target)) => target,
            // A TOP-LEVEL `var` has no receiver at all; its increment reads and writes the same
            // property with no dispatch or extension receiver.
            Some(StmtLowering::TopLevelPropertySet(access)) => {
                let getter = Self::external_property_getter(&access.property, false);
                let setter = Self::external_property_setter(&access.property, false);
                return self.property_inc_dec_write(
                    statement,
                    dec,
                    prefix,
                    span,
                    cause,
                    PropertyIncDecTarget {
                        declaration: access.property.stable_declaration,
                        external_getter: getter,
                        external_setter: setter,
                        dispatch_receiver: None,
                        extension_receiver: None,
                        context_args: &access.context_args,
                    },
                );
            }
            _ => return Ok(None),
        };
        let (
            declaration,
            external_getter,
            external_setter,
            dispatch_receiver,
            extension_receiver,
            context_args,
        ) = match *target {
            crate::resolve::ImplicitPropertyWriteTarget::Member {
                receiver,
                stable_declaration,
                context_args,
                getter,
                setter,
                ..
            } => {
                let external_getter = getter.as_deref().and_then(Self::external_member_getter);
                let external_setter = setter
                    .as_deref()
                    .and_then(|setter| Self::external_member_setter(receiver.ty, &setter.callable));
                let Some(receiver) = self.materialize_implicit_receiver(cause, span, &receiver)?
                else {
                    return Ok(None);
                };
                (
                    stable_declaration,
                    external_getter,
                    external_setter,
                    Some(receiver),
                    None,
                    context_args,
                )
            }
            crate::resolve::ImplicitPropertyWriteTarget::Extension { receiver, access } => {
                let external_getter = Self::external_property_getter(&access.property, true);
                let external_setter = Self::external_property_setter(&access.property, true);
                let Some(receiver) = self.materialize_implicit_receiver(cause, span, &receiver)?
                else {
                    return Ok(None);
                };
                (
                    access.property.stable_declaration,
                    external_getter,
                    external_setter,
                    None,
                    Some(receiver),
                    access.context_args,
                )
            }
        };
        self.property_inc_dec_write(
            statement,
            dec,
            prefix,
            span,
            cause,
            PropertyIncDecTarget {
                declaration,
                external_getter,
                external_setter,
                dispatch_receiver,
                extension_receiver,
                context_args: &context_args,
            },
        )
    }

    /// The shared read → operator → write triple for a property increment, once its target and
    /// receivers are known.
    fn property_inc_dec_write(
        &mut self,
        statement: StmtId,
        dec: bool,
        prefix: bool,
        span: Option<Span>,
        cause: OriginId,
        access: PropertyIncDecTarget<'_>,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        let PropertyIncDecTarget {
            declaration,
            external_getter,
            external_setter,
            dispatch_receiver,
            extension_receiver,
            context_args,
        } = access;
        let read_target =
            self.property_target_at(span, declaration, external_getter, false, &[])?;
        let write_target =
            self.property_target_at(span, declaration, external_setter, true, &[])?;
        let resolution = self
            .info
            .resolved_inc_dec
            .get(&crate::resolve::IncDecSite::Statement(statement))
            .copied()
            .ok_or_else(|| {
                self.failure(
                    span,
                    BodyCheckFailureKind::UnsupportedStatement(super::StatementForm::IncDec),
                )
            })?;
        let context_arguments =
            self.property_context_arguments(span, cause, declaration, context_args)?;
        let origin = cause;
        let span =
            span.ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let receiver_ty = self.resolved_type(span, resolution.receiver_ty)?;
        let substitutions: Box<[FirTypeSubstitution]> = Box::new([]);
        let property_read = PropertyReadAccess {
            target: &read_target,
            dispatch_receiver,
            extension_receiver,
            context_arguments: &context_arguments,
            substitutions: &substitutions,
        };
        let read = self.selected_property_read(origin, receiver_ty, property_read);
        // A postfix statement keeps kotlinc's shape `{ val t = read; write(t.inc()); t }`: the old
        // value is stored in a temporary before the write, even though the value is discarded.
        let mut statements = Vec::new();
        let mut old_value = None;
        let read = if prefix {
            read
        } else {
            let temporary = self.allocate_local();
            statements.push(self.body.add_statement(FirStatement {
                origin,
                kind: FirStatementKind::Local {
                    target: temporary,
                    ty: receiver_ty,
                    mutable: false,
                    lateinit: false,
                    deferred: false,
                    initializer: Some(read),
                    conversion: None,
                },
            }));
            old_value = Some(self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::ValueRead(temporary),
            }));
            self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::ValueRead(temporary),
            })
        };
        let convention = if dec { "dec" } else { "inc" };
        let updated_kind = if self
            .info
            .resolved_stmt_operator_call(statement, convention)
            .is_some()
        {
            self.zero_arg_statement_operator_call_on_value(statement, convention, read)?
        } else {
            FirExprKind::Unary {
                operation: if dec {
                    super::FirUnaryOperation::Decrement
                } else {
                    super::FirUnaryOperation::Increment
                },
                operand: read,
            }
        };
        let updated_ty = self.resolved_type(span, resolution.updated_ty)?;
        let updated = self.body.add_expr(FirExpr {
            origin,
            ty: updated_ty,
            kind: updated_kind,
        });
        let write = FirExprKind::PropertyWrite {
            target: write_target,
            dispatch_receiver,
            extension_receiver,
            context_arguments: context_arguments.clone(),
            value: updated,
            conversion: None,
            substitutions: substitutions.clone(),
            delegated_forwarder: None,
        };
        if let Some(old_value) = old_value {
            let write = self.body.add_expr(FirExpr {
                origin,
                ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
                kind: write,
            });
            statements.push(self.body.add_statement(FirStatement {
                origin,
                kind: FirStatementKind::Expression(write),
            }));
            // The discarded value is still the block's result, read and dropped after the block
            // closes: the temporary is read twice before the backend's peephole drops that read,
            // so it is not folded away. Recording the postfix update keeps that close between
            // the read and its discard.
            let update = self.body.add_expr(FirExpr {
                origin,
                ty: receiver_ty,
                kind: FirExprKind::Block {
                    statements: statements.into_boxed_slice(),
                    result: Some(old_value),
                },
            });
            self.body.record_postfix_update(update);
            let discarded = self.body.add_statement(FirStatement {
                origin,
                kind: FirStatementKind::Expression(update),
            });
            return Ok(Some(FirExprKind::Block {
                statements: Box::new([discarded]),
                result: None,
            }));
        }
        // `++p` is `p = p.inc()` and THEN the value of `p`, which for a property is a fresh read
        // through its getter. The value is discarded in statement position, but the read is not
        // discardable: a custom getter is a call, and how many times it runs is observable
        // (`codegen/box/intrinsics/prefixIncDec.kt`, `codegen/box/statics/incInObject.kt`). The
        // postfix form above keeps the OLD value and so reads once, which is why only this arm
        // reads again.
        let write = self.body.add_expr(FirExpr {
            origin,
            ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
            kind: write,
        });
        let statements = Box::new([self.body.add_statement(FirStatement {
            origin,
            kind: FirStatementKind::Expression(write),
        })]);
        let reread = self.selected_property_read(origin, updated_ty, property_read);
        Ok(Some(FirExprKind::Block {
            statements,
            result: Some(reread),
        }))
    }

    /// One read of the SELECTED property access.
    ///
    /// A prefix increment reads twice, and the second read is the same selection as the first: the
    /// same getter, receivers, context arguments, and declaration substitutions. Spelling it out a
    /// second time invites exactly one class of bug — a part of the selection silently left off,
    /// which for a context-parameter property means emitting its getter again with the operands
    /// missing — so both reads are built here instead.
    fn selected_property_read(
        &mut self,
        origin: OriginId,
        ty: ResolvedTy,
        access: PropertyReadAccess<'_>,
    ) -> FirExprId {
        let PropertyReadAccess {
            target,
            dispatch_receiver,
            extension_receiver,
            context_arguments,
            substitutions,
        } = access;
        self.body.add_expr(FirExpr {
            origin,
            ty,
            kind: FirExprKind::PropertyRead {
                target: target.clone(),
                dispatch_receiver,
                extension_receiver,
                context_arguments: context_arguments.into(),
                substitutions: substitutions.into(),
                delegated_forwarder: None,
            },
        })
    }

    /// `p++` / `++p` in VALUE position where `p` is a property (a member reached through an implicit
    /// receiver, or a top-level `var`). Getter-call COUNT is observable, so both forms match kotlinc
    /// exactly (verified against it with a counting getter):
    ///   postfix `t = read; write(op(t)); t`   — ONE read, the old value is the bound temporary
    ///   prefix  `write(op(read)); read`       — TWO reads, the result re-reads after writeback
    ///
    /// The prefix re-read is not redundant: property storage cannot carry the flow fact that a
    /// lexical local can, so its result keeps the selected receiver view rather than the operator's.
    ///
    /// `None` when the expression is not a property increment, so the caller keeps its own
    /// `UnknownLocal` diagnosis for a genuinely unknown name.
    pub(super) fn property_inc_dec_expression(
        &mut self,
        expression: ExprId,
        target: ExprId,
        decrement: bool,
        prefix: bool,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        let cause = self.expression_origin(expression)?;
        // `field++` inside an accessor, in VALUE position. The backing field is addressed directly —
        // no getter, no setter — so this is the expression analogue of the statement arm added for
        // `field++` as a statement.
        if matches!(
            self.info.expr_lowers.get(&target),
            Some(ExprLowering::BackingFieldRead { .. })
        ) {
            let property = self.enclosing_property(target)?;
            let span = self
                .file
                .expr_span(expression)
                .ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
            let cause = self.expression_origin(expression)?;
            let resolution = self
                .info
                .resolved_inc_dec
                .get(&crate::resolve::IncDecSite::Expression(expression))
                .copied()
                .ok_or_else(|| {
                    self.failure(
                        Some(span),
                        BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::IncDec),
                    )
                })?;
            let read_ty = self.resolved_type(span, resolution.receiver_ty)?;
            let updated_ty = self.resolved_type(span, resolution.updated_ty)?;
            let object = self.backing_field_read_object(target);
            let dispatch_receiver =
                self.backing_field_dispatch_receiver(property, cause, Some(span), object.as_ref())?;
            let read = self.body.add_expr(FirExpr {
                origin: cause,
                ty: read_ty,
                kind: FirExprKind::BackingFieldRead {
                    target: property,
                    dispatch_receiver,
                },
            });
            let temporary = self.allocate_local();
            let (bound, bound_ty) = if prefix {
                let updated = self.property_increment_value(expression, target, decrement)?;
                (updated, updated_ty)
            } else {
                (read, read_ty)
            };
            let mut statements = vec![self.body.add_statement(FirStatement {
                origin: cause,
                kind: FirStatementKind::Local {
                    target: temporary,
                    ty: bound_ty,
                    mutable: false,
                    lateinit: false,
                    deferred: false,
                    initializer: Some(bound),
                    conversion: None,
                },
            })];
            let stored = self.body.add_expr(FirExpr {
                origin: cause,
                ty: bound_ty,
                kind: FirExprKind::ValueRead(temporary),
            });
            let value = if prefix {
                stored
            } else {
                let operand = self.body.add_expr(FirExpr {
                    origin: cause,
                    ty: bound_ty,
                    kind: FirExprKind::ValueRead(temporary),
                });
                self.body.add_expr(FirExpr {
                    origin: cause,
                    ty: updated_ty,
                    kind: FirExprKind::Unary {
                        operation: if decrement {
                            super::FirUnaryOperation::Decrement
                        } else {
                            super::FirUnaryOperation::Increment
                        },
                        operand,
                    },
                })
            };
            let write = self.body.add_expr(FirExpr {
                origin: cause,
                ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
                kind: FirExprKind::BackingFieldWrite {
                    target: property,
                    dispatch_receiver,
                    value,
                    conversion: None,
                },
            });
            statements.push(self.body.add_statement(FirStatement {
                origin: cause,
                kind: FirStatementKind::Expression(write),
            }));
            return Ok(Some(FirExprKind::Block {
                statements: statements.into_boxed_slice(),
                result: Some(stored),
            }));
        }
        let selected = self.info.expr_lowers.get(&expression).cloned();
        let (
            declaration,
            external_getter,
            external_setter,
            dispatch_receiver,
            extension_receiver,
            context_args,
        ) = match selected {
            Some(ExprLowering::TopLevelPropertyIncDec(access)) => {
                let getter = Self::external_property_getter(&access.property, false);
                let setter = Self::external_property_setter(&access.property, false);
                (
                    access.property.stable_declaration,
                    getter,
                    setter,
                    None,
                    None,
                    access.context_args,
                )
            }
            Some(ExprLowering::ImplicitPropertyIncDec(target)) => match *target {
                crate::resolve::ImplicitPropertyWriteTarget::Member {
                    receiver,
                    stable_declaration,
                    context_args,
                    getter,
                    setter,
                    ..
                } => {
                    let external_getter = getter.as_deref().and_then(Self::external_member_getter);
                    let external_setter = setter.as_deref().and_then(|setter| {
                        Self::external_member_setter(receiver.ty, &setter.callable)
                    });
                    let Some(receiver) =
                        self.materialize_implicit_receiver(cause, span, &receiver)?
                    else {
                        return Ok(None);
                    };
                    (
                        stable_declaration,
                        external_getter,
                        external_setter,
                        Some(receiver),
                        None,
                        context_args,
                    )
                }
                crate::resolve::ImplicitPropertyWriteTarget::Extension { receiver, access } => {
                    let external_getter = Self::external_property_getter(&access.property, true);
                    let external_setter = Self::external_property_setter(&access.property, true);
                    let Some(receiver) =
                        self.materialize_implicit_receiver(cause, span, &receiver)?
                    else {
                        return Ok(None);
                    };
                    (
                        access.property.stable_declaration,
                        external_getter,
                        external_setter,
                        None,
                        Some(receiver),
                        access.context_args,
                    )
                }
            },
            _ => return Ok(None),
        };
        let span =
            span.ok_or_else(|| self.failure(None, BodyCheckFailureKind::MissingSourceSpan))?;
        let context_arguments = self.property_context_arguments(
            self.file.expr_span(expression),
            cause,
            declaration,
            &context_args,
        )?;
        let read_target =
            self.property_target_at(Some(span), declaration, external_getter, false, &[])?;
        let write_target =
            self.property_target_at(Some(span), declaration, external_setter, true, &[])?;
        let resolution = self
            .info
            .resolved_inc_dec
            .get(&crate::resolve::IncDecSite::Expression(expression))
            .copied()
            .ok_or_else(|| {
                self.failure(
                    Some(span),
                    BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::IncDec),
                )
            })?;
        let read_ty = self.resolved_type(span, resolution.receiver_ty)?;
        let updated_ty = self.resolved_type(span, resolution.updated_ty)?;
        let substitutions: Box<[FirTypeSubstitution]> = Box::new([]);
        let property_read = PropertyReadAccess {
            target: &read_target,
            dispatch_receiver,
            extension_receiver,
            context_arguments: &context_arguments,
            substitutions: &substitutions,
        };
        let read = self.selected_property_read(cause, read_ty, property_read);
        let convention = if decrement { "dec" } else { "inc" };
        let increment = |checker: &mut Self, operand| -> Result<FirExprId, BodyCheckFailure> {
            let kind = if checker.selected_operator(expression, convention) {
                if let Some(ResolvedCall::LocalFunction(selected)) = checker
                    .info
                    .resolved_operator_call(expression, convention)
                    .cloned()
                {
                    checker.local_operator_call_on_value(
                        checker.file.expr_span(expression),
                        cause,
                        crate::resolve::capture_field_order::CaptureReadSite::Expr(expression),
                        &selected,
                        operand,
                        &[],
                    )?
                } else {
                    FirExprKind::Call(checker.source_member_operator_call_on_value(
                        expression,
                        convention,
                        operand,
                        &[],
                    )?)
                }
            } else {
                FirExprKind::Unary {
                    operation: if decrement {
                        super::FirUnaryOperation::Decrement
                    } else {
                        super::FirUnaryOperation::Increment
                    },
                    operand,
                }
            };
            Ok(checker.body.add_expr(FirExpr {
                origin: cause,
                ty: updated_ty,
                kind,
            }))
        };
        let mut statements = Vec::new();
        let (value, result_source) = if prefix {
            (increment(self, read)?, None)
        } else {
            let temporary = self.allocate_local();
            statements.push(self.body.add_statement(FirStatement {
                origin: cause,
                kind: FirStatementKind::Local {
                    target: temporary,
                    ty: read_ty,
                    mutable: false,
                    lateinit: false,
                    deferred: false,
                    initializer: Some(read),
                    conversion: None,
                },
            }));
            let stored = self.body.add_expr(FirExpr {
                origin: cause,
                ty: read_ty,
                kind: FirExprKind::ValueRead(temporary),
            });
            (increment(self, stored)?, Some(temporary))
        };
        let write = self.body.add_expr(FirExpr {
            origin: cause,
            ty: ResolvedTy::new(Ty::Unit).expect("Unit is a publishable FIR type"),
            kind: FirExprKind::PropertyWrite {
                target: write_target,
                dispatch_receiver,
                extension_receiver,
                context_arguments: context_arguments.clone(),
                value,
                conversion: None,
                substitutions: substitutions.clone(),
                delegated_forwarder: None,
            },
        });
        statements.push(self.body.add_statement(FirStatement {
            origin: cause,
            kind: FirStatementKind::Expression(write),
        }));
        let result_ty = self.expression_type(expression)?;
        let result = match result_source {
            Some(temporary) => self.body.add_expr(FirExpr {
                origin: cause,
                ty: result_ty,
                kind: FirExprKind::ValueRead(temporary),
            }),
            // Prefix re-reads the property after the write, exactly as kotlinc does — the same
            // selected access as the first read, context arguments included.
            None => self.selected_property_read(cause, result_ty, property_read),
        };
        Ok(Some(FirExprKind::Block {
            statements: statements.into_boxed_slice(),
            result: Some(result),
        }))
    }

    fn property_increment_value(
        &mut self,
        expression: ExprId,
        target: ExprId,
        decrement: bool,
    ) -> Result<FirExprId, BodyCheckFailure> {
        let convention = if decrement { "dec" } else { "inc" };
        let kind = if self.selected_operator(expression, convention) {
            self.zero_arg_expression_operator_call(expression, convention, target)?
        } else {
            FirExprKind::Unary {
                operation: if decrement {
                    FirUnaryOperation::Decrement
                } else {
                    FirUnaryOperation::Increment
                },
                operand: self.expression(target)?,
            }
        };
        self.add_expression(expression, kind)
    }

    pub(super) fn source_property_write(
        &mut self,
        statement: StmtId,
        receiver: Option<ExprId>,
        value: ExprId,
    ) -> Result<Option<FirExprKind>, BodyCheckFailure> {
        let span = self.file.stmt_spans.get(statement.0 as usize).copied();
        let cause = self.statement_origin(statement)?;
        let selected = self.info.stmt_lowers.get(&statement).cloned();
        // A write carries the same type arguments as a read of the property. The selected property
        // is what `selected_property_substitutions` unifies; arms that only have a declaration
        // identity leave this empty and publish no arguments.
        let mut selected_property = None;
        let mut member_extension_type_arguments = None;
        let (declaration, external, dispatch_receiver, mut extension_receiver, context_args) =
            match selected {
                Some(StmtLowering::TopLevelPropertySet(access)) => {
                    selected_property = Some(access.property.clone());
                    (
                        access.property.stable_declaration,
                        Self::external_property_setter(&access.property, false),
                        None,
                        None,
                        access.context_args,
                    )
                }
                Some(StmtLowering::MemberPropertyWrite {
                    mut stable_declaration,
                    backing_field,
                    setter,
                    setter_declaration,
                    owner,
                    name,
                    context_access,
                    ..
                }) => {
                    let Some(receiver) = receiver else {
                        return Ok(None);
                    };
                    let receiver_ty = self
                        .info
                        .unnarrowed_dispatch_calls
                        .get(&receiver)
                        .copied()
                        .unwrap_or_else(|| self.info.semantic_ty(receiver));
                    let dispatch_receiver = FirReceiver {
                        value: self.expression(receiver)?,
                        conversion: None,
                    };
                    let dispatch_receiver =
                        self.unnarrowed_receiver(receiver, dispatch_receiver)?;
                    if backing_field {
                        let declaration = stable_declaration.ok_or_else(|| {
                            self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
                        })?;
                        let target = self
                            .index
                            .property_for_declaration(declaration)
                            .ok_or_else(|| {
                                self.failure(
                                    span,
                                    BodyCheckFailureKind::MissingStablePropertyTarget,
                                )
                            })?;
                        return Ok(Some(FirExprKind::BackingFieldWrite {
                            target,
                            dispatch_receiver: Some(dispatch_receiver),
                            value: self.expression(value)?,
                            conversion: None,
                        }));
                    }
                    if stable_declaration.is_none() {
                        let context_count = context_access
                            .as_deref()
                            .map_or(0, |access| access.context_args.len());
                        stable_declaration = super::redeclared_members::redeclared_member_property(
                            self.index,
                            self.source.raw(),
                            owner,
                            &name,
                            context_count,
                        );
                    }
                    let external = stable_declaration
                        .is_none()
                        .then(|| {
                            setter
                                .as_deref()
                                .or_else(|| {
                                    context_access
                                        .as_ref()
                                        .and_then(|access| access.property.setter.as_deref())
                                })
                                .and_then(|setter| {
                                    setter.external_property_identity.map(|property| {
                                        ExternalPropertyTarget {
                                            declaring_receiver: None,
                                            property,
                                            receiver: Some(receiver_ty),
                                            parameters: setter.params.clone(),
                                            result: setter.ret,
                                            extension_receiver_parameter: None,

                                            metadata_constant_read: false,
                                            semantic_role: None,
                                        }
                                    })
                                })
                        })
                        .flatten();
                    if stable_declaration.is_none() && external.is_none() {
                        let setter = setter
                            .as_deref()
                            .or_else(|| {
                                context_access
                                    .as_ref()
                                    .and_then(|access| access.property.setter.as_deref())
                            })
                            .ok_or_else(|| {
                                self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                            })?;
                        let mut selected = crate::symbol_resolver::ResolvedMember::from_callable(
                            receiver_ty,
                            setter.clone(),
                            false,
                        );
                        selected.member.stable_declaration = setter_declaration.or_else(|| {
                            context_access.as_ref().and_then(|access| {
                                access
                                    .property
                                    .setter_declaration
                                    .or(access.property.stable_declaration)
                            })
                        });
                        selected.context_args = context_access
                            .as_ref()
                            .map(|access| {
                                access
                                    .context_args
                                    .iter()
                                    .cloned()
                                    .map(Some)
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        return self
                            .selected_member_setter_call(value, &selected, dispatch_receiver)
                            .map(Some);
                    }
                    (
                        stable_declaration,
                        external,
                        Some(dispatch_receiver),
                        None,
                        context_access.map_or_else(Vec::new, |access| access.context_args),
                    )
                }
                Some(StmtLowering::ExtensionPropertyWrite { access }) => {
                    let Some(receiver) = receiver else {
                        return Ok(None);
                    };
                    selected_property = Some(access.property.clone());
                    let extension_receiver = Some(FirReceiver {
                        value: self.expression(receiver)?,
                        conversion: None,
                    });
                    let dispatch_receiver = access
                        .property
                        .setter
                        .as_ref()
                        .and_then(|setter| setter.singleton_dispatch.as_deref())
                        .map(|singleton| self.singleton_call_receiver(value, singleton))
                        .transpose()?;
                    (
                        access.property.stable_declaration,
                        Self::external_property_setter(&access.property, true),
                        dispatch_receiver,
                        extension_receiver,
                        access.context_args,
                    )
                }
                Some(StmtLowering::ImplicitPropertyWrite(target)) => match *target {
                    crate::resolve::ImplicitPropertyWriteTarget::Member {
                        receiver,
                        stable_declaration,
                        context_args,
                        setter,
                        ..
                    } => {
                        let receiver_ty = receiver.ty;
                        let external = setter.as_deref().and_then(|setter| {
                            setter.callable.external_property_identity.map(|property| {
                                ExternalPropertyTarget {
                                    declaring_receiver: None,
                                    property,
                                    receiver: Some(receiver_ty),
                                    parameters: setter.callable.params.clone(),
                                    result: setter.callable.ret,
                                    extension_receiver_parameter: None,

                                    metadata_constant_read: false,
                                    semantic_role: None,
                                }
                            })
                        });
                        let Some(dispatch_receiver) =
                            self.materialize_implicit_receiver(cause, span, &receiver)?
                        else {
                            return Ok(None);
                        };
                        if stable_declaration.is_none() && external.is_none() {
                            let setter = setter.ok_or_else(|| {
                                self.failure(span, BodyCheckFailureKind::MissingStableCallTarget)
                            })?;
                            let mut selected =
                                crate::symbol_resolver::ResolvedMember::from_callable(
                                    receiver_ty,
                                    setter.callable,
                                    false,
                                );
                            selected.context_args =
                                context_args.iter().cloned().map(Some).collect();
                            selected.member.stable_declaration = setter.stable_declaration;
                            return self
                                .selected_member_setter_call(value, &selected, dispatch_receiver)
                                .map(Some);
                        }
                        (
                            stable_declaration,
                            external,
                            Some(dispatch_receiver),
                            None,
                            context_args,
                        )
                    }
                    crate::resolve::ImplicitPropertyWriteTarget::Extension { receiver, access } => {
                        let Some(receiver) =
                            self.materialize_implicit_receiver(cause, span, &receiver)?
                        else {
                            return Ok(None);
                        };
                        selected_property = Some(access.property.clone());
                        let dispatch_receiver = access
                            .property
                            .setter
                            .as_ref()
                            .and_then(|setter| setter.singleton_dispatch.as_deref())
                            .map(|singleton| self.singleton_call_receiver(value, singleton))
                            .transpose()?;
                        (
                            access.property.stable_declaration,
                            Self::external_property_setter(&access.property, true),
                            dispatch_receiver,
                            Some(receiver),
                            access.context_args,
                        )
                    }
                },
                Some(StmtLowering::MemberExtensionPropertyWrite {
                    stable_declaration,
                    setter,
                    dispatch_receiver,
                    context_args,
                    type_arguments,
                    ..
                }) => {
                    let Some(receiver) = receiver else {
                        return Ok(None);
                    };
                    let Some(dispatch_receiver) =
                        self.materialize_implicit_receiver(cause, span, &dispatch_receiver)?
                    else {
                        return Ok(None);
                    };
                    let external = setter.and_then(|setter| {
                        setter
                            .external_property_identity
                            .map(|property| ExternalPropertyTarget {
                                declaring_receiver: None,
                                property,
                                receiver: Some(Ty::obj_name(setter.owner)),
                                parameters: setter.params.clone(),
                                result: setter.ret,
                                extension_receiver_parameter: Some(
                                    u32::try_from(context_args.len())
                                        .expect("FIR parameter ordinals fit in u32"),
                                ),

                                metadata_constant_read: false,
                                semantic_role: None,
                            })
                    });
                    member_extension_type_arguments = type_arguments;
                    (
                        stable_declaration,
                        external,
                        Some(dispatch_receiver),
                        Some(FirReceiver {
                            value: self.expression(receiver)?,
                            conversion: None,
                        }),
                        context_args,
                    )
                }
                Some(StmtLowering::AssociatedPropertyWrite {
                    stable_declaration,
                    external_identity,
                    owner,
                    ref name,
                    ty,
                }) => {
                    let stable_declaration = stable_declaration.or_else(|| {
                        super::redeclared_members::redeclared_member_property(
                            self.index,
                            self.source.raw(),
                            owner,
                            name,
                            0,
                        )
                    });
                    (
                        stable_declaration,
                        if stable_declaration.is_some() {
                            None
                        } else {
                            external_identity.map(|property| ExternalPropertyTarget {
                                declaring_receiver: None,
                                property,
                                receiver: None,
                                parameters: vec![ty],
                                result: Ty::Unit,
                                extension_receiver_parameter: None,

                                metadata_constant_read: false,
                                semantic_role: None,
                            })
                        },
                        None,
                        None,
                        Vec::new(),
                    )
                }
                None => return Ok(None),
                Some(
                    StmtLowering::LocalFunction(_)
                    | StmtLowering::PlusAssign(_)
                    | StmtLowering::OverloadedAssignment { .. }
                    | StmtLowering::BackingFieldWrite { .. }
                    | StmtLowering::DeferredPropertyWrite { .. }
                    | StmtLowering::SuperPropertyWrite { .. }
                    | StmtLowering::Erased,
                ) => return Ok(None),
            };
        let declared_extension_receiver = declaration
            .and_then(|declaration| self.index.property_for_declaration(declaration))
            .and_then(|property| self.index.property(property))
            .and_then(|property| property.extension_receiver)
            .map(ResolvedTy::get);
        if let (Some(receiver), Some(target)) =
            (extension_receiver.as_mut(), declared_extension_receiver)
        {
            receiver.conversion = self.receiver_conversion(
                value,
                cause,
                *receiver,
                Some(crate::types::stored_value_ty(target)),
            )?;
        }
        let context_arguments = self.property_context_arguments(
            self.file.expr_span(value),
            cause,
            declaration,
            &context_args,
        )?;
        let value_target = declaration
            .and_then(|declaration| self.index.signature(declaration))
            .map(|signature| signature.result)
            .or_else(|| {
                external
                    .as_ref()
                    .and_then(|target| target.parameters.last().copied())
                    .and_then(|ty| ResolvedTy::new(ty).ok())
            })
            .ok_or_else(|| self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget))?;
        let (checked_value, conversion) =
            self.checked_assigned_value(value, value_target, cause)?;
        let substitutions = match selected_property.as_ref() {
            Some(property) => {
                self.selected_property_substitutions(value, declaration, property, true)?
            }
            None => self.member_extension_substitutions(
                value,
                declaration,
                None,
                member_extension_type_arguments.as_deref(),
            )?,
        };
        let target = self.property_target(value, declaration, external, true, &substitutions)?;
        Ok(Some(FirExprKind::PropertyWrite {
            target,
            dispatch_receiver,
            extension_receiver,
            context_arguments,
            value: checked_value,
            conversion,
            substitutions,
            delegated_forwarder: None,
        }))
    }

    /// Check a member access the checker selected as a zero-argument member CALL.
    ///
    /// Kotlin's property syntax reads a JVM `getX()` with no Kotlin property metadata behind it
    /// (`ArrayList.size` → `Collection.getSize()`), and the checker records that as a member call.
    /// Both providers route through the shared operator/call target mapping, so a dependency getter
    /// is a linkage difference rather than a missing target.
    pub(super) fn zero_argument_member_read(
        &mut self,
        expression: ExprId,
        receiver: ExprId,
    ) -> Result<FirExprKind, BodyCheckFailure> {
        let span = self.file.expr_span(expression);
        // `super.prop` reads the SUPER accessor, and the checker records that selection in
        // `resolved_super_calls` rather than `resolved_calls` — the same channel a `super.f()` call
        // uses, which `qualified_call` already consults. Reading it here is what makes a super
        // property read resolve instead of reporting an unsupported member expression.
        if let Some(target) = self.info.resolved_super_call(expression).cloned() {
            return self.selected_super_property_read(expression, &target);
        }
        // A qualified spelling can denote a VALUE rather than a member read: `C.Companion` is the
        // companion instance and `E.ENTRY` is an enum entry. The bare-name arm already consumes both
        // channels; a qualified one reaches here, so read them here too rather than demanding a
        // resolved call that was never recorded.
        if let Some(ExprLowering::SingletonValue(singleton)) =
            self.info.expr_lowers.get(&expression)
        {
            return Ok(FirExprKind::SingletonValue {
                classifier: singleton.classifier,
            });
        }
        if let Some(entry) = self.info.resolved_enum_entry(expression) {
            let entry = entry.clone();
            return self.enum_entry_kind(expression, &entry);
        }
        // `::v.isInitialized` on a `lateinit var`. kotlinc compiles it to a NULL CHECK on the
        // backing field — a lateinit field holds `null` until assigned — so there is no reflection
        // and no `KProperty` value involved.
        if let Some(ExprLowering::LateinitInitialized { declaration, .. }) =
            self.info.expr_lowers.get(&expression).cloned()
        {
            let target = declaration
                .and_then(|declaration| self.index.property_for_declaration(declaration))
                .ok_or_else(|| {
                    self.failure(span, BodyCheckFailureKind::MissingStablePropertyTarget)
                })?;
            let cause = self.expression_origin(expression)?;
            let dispatch_receiver =
                self.backing_field_dispatch_receiver(target, cause, span, None)?;
            let field = self.body.add_expr(FirExpr {
                origin: cause,
                ty: ResolvedTy::new(Ty::nullable(Ty::obj("kotlin/Any")))
                    .expect("a nullable Any is a publishable FIR type"),
                kind: FirExprKind::LateinitFieldRead {
                    target,
                    dispatch_receiver,
                },
            });
            let null = self.body.add_expr(FirExpr {
                origin: cause,
                ty: ResolvedTy::new(Ty::Null).expect("Null is a publishable FIR type"),
                kind: FirExprKind::Constant(FirConstant::Null),
            });
            return Ok(FirExprKind::Binary {
                operation: FirBinaryOperation::ReferentialNotEqual,
                lhs: field,
                rhs: null,
                zero_divisor: None,
                source_operator: false,
            });
        }
        let selected = self
            .info
            .resolved_calls
            .get(&expression)
            .cloned()
            .ok_or_else(|| {
                self.failure(
                    span,
                    BodyCheckFailureKind::UnsupportedExpression(ExpressionForm::Member),
                )
            })?;
        let selected = self.selected_call_target(span, Some(&selected))?;
        if !selected.context_arguments.is_empty()
            || selected.vararg.is_some()
            || !selected.value_parameters.is_empty()
        {
            return Err(self.failure(span, BodyCheckFailureKind::UnsupportedCallShape));
        }
        let bound = FirReceiver {
            value: self.expression(receiver)?,
            conversion: None,
        };
        let parameter_types = selected.parameter_types();
        Ok(FirExprKind::Call(FirCall {
            target: selected.target,
            dispatch_receiver: (!selected.extension).then_some(bound),
            extension_receiver: selected.extension.then_some(bound),
            parameter_types,
            arguments: Box::new([]),
            substitutions: Box::new([]),
            delegated_forwarder: None,
        }))
    }
}
