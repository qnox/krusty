//! Materialization of a checker-selected implicit receiver as a checked FIR value, with the
//! smart cast that narrows it.

use super::*;

impl BodyFirChecker<'_> {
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
        if let Some(owner) = self
            .info
            .narrowed_this_member
            .get(&cause_expression)
            .copied()
        {
            receiver = receiver
                .map(|receiver| {
                    let span = self.file.expr_span(cause_expression);
                    self.narrowed_implicit_receiver(receiver, owner, cause, span)
                })
                .transpose()?;
        }
        Ok(receiver)
    }

    pub(super) fn materialize_implicit_receiver(
        &mut self,
        cause: OriginId,
        span: Option<Span>,
        selected: &crate::resolve::ImplicitReceiverSelection,
    ) -> Result<Option<FirReceiver>, BodyCheckFailure> {
        let receiver = self.materialize_unnarrowed_implicit_receiver(cause, span, selected)?;
        match (receiver, selected.narrowed_to) {
            (Some(receiver), Some(owner)) => self
                .narrowed_implicit_receiver(receiver, owner, cause, span)
                .map(Some),
            (receiver, _) => Ok(receiver),
        }
    }

    /// `receiver` under the smart cast that narrowed it to `owner`.
    fn narrowed_implicit_receiver(
        &mut self,
        mut receiver: FirReceiver,
        owner: crate::types::TypeName,
        cause: OriginId,
        span: Option<Span>,
    ) -> Result<FirReceiver, BodyCheckFailure> {
        let to = ResolvedTy::new(Ty::obj_name(owner))
            .map_err(|error| self.failure(span, BodyCheckFailureKind::UnpublishableType(error)))?;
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
        Ok(receiver)
    }

    fn materialize_unnarrowed_implicit_receiver(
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
}
