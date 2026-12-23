//! Selecting the field-visible type and storage operation for explicit backing-field reads.
//!
//! The property keeps its public type for a subclass value and for code outside the declaring
//! class. Inside that class, an exact owner instance exposes the narrower field type and loads
//! the field when the property does not dispatch. A nested or inner class keeps that type and
//! calls the getter. These decisions consume stable receiver and owner identities from the scope
//! tower rather than recovering them from source spelling.

use super::*;

/// Why a published property declaration does or does not decide an explicit backing-field load.
enum PublishedBackingFieldLoad {
    Loads(bool),
    NoHeader,
    UnknownOwner,
}

/// Semantic inputs captured for an implicit dispatch-property read.
pub(super) struct DispatchPropertyRead {
    pub(super) receiver: ImplicitReceiver,
    pub(super) receiver_identity: (usize, usize),
    pub(super) owner_storage: bool,
    pub(super) binding_ty: Ty,
    pub(super) declared_ty: Ty,
    pub(super) selected_ty: Ty,
}

impl Checker<'_> {
    /// Check a name with its expected type visible to an explicit-backing-field read.
    /// [`Checker::expr`] takes `expected` before the name is resolved, so the refinement
    /// would otherwise see no expected type and cast a getter the public type already satisfies.
    pub(super) fn name_expr(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: String,
        expected: Option<Ty>,
    ) -> Ty {
        let saved = std::mem::replace(&mut self.expected, expected);
        let ty = self.expr_inner_name(scope, expression, name, expected);
        self.expected = saved;
        ty
    }

    /// Record the property read, then type a nested use of an explicit backing field.
    pub(super) fn refined_property_read(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: Option<ExprId>,
        receiver_ty: Ty,
        selection: PropertyReadSelection,
    ) -> Ty {
        let selected = self.record_property_read(scope, expression, selection);
        self.refine_nested_backing_field_read(expression, receiver_ty, selected, self.expected)
    }

    /// Check explicit backing-field initializer bodies and publish the storage type visible to
    /// subsequent member bodies. A non-local property's storage type is a finalized Pass-1 fact;
    /// this pass uses its stable declaration identity and never derives that fact from body syntax.
    /// Body-local classes are the exception because their signatures deliberately remain on the
    /// lexical body rung until this bounded class check.
    pub(super) fn check_explicit_backing_field_initializers(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        declaration: DeclId,
        current_owner: Option<TypeName>,
        body_local_class: bool,
        properties: &mut [ScopedProperty],
    ) {
        let default_owned_class = self.signature_defaults_only
            && self.checked_local_class_declarations.contains(&declaration);
        if self.signature_defaults_only && !default_owned_class {
            return;
        }
        self.with_scoped_capture_identities(|checker| {
            checker.check_explicit_backing_field_initializers_impl(
                scope,
                class,
                declaration,
                current_owner,
                body_local_class,
                properties,
            );
        });
    }

    fn check_explicit_backing_field_initializers_impl(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        declaration: DeclId,
        current_owner: Option<TypeName>,
        body_local_class: bool,
        properties: &mut [ScopedProperty],
    ) {
        let field_scope = scope.child(ScopeKind::Block);
        let field_scope = &field_scope;
        for property in properties.iter() {
            self.declare_scoped_property(field_scope, property, false);
        }
        let primary_parameter_types = current_owner
            .and_then(|owner| self.fed_source().classifier(owner))
            .and_then(|classifier| {
                classifier
                    .constructors
                    .first()
                    .and_then(|constructor| constructor.params.get(..class.props.len()))
                    .map(|parameters| parameters.to_vec())
            })
            .unwrap_or_else(|| {
                class
                    .props
                    .iter()
                    .map(|parameter| self.type_ref_ty(field_scope, &parameter.ty))
                    .collect()
            });
        self.declare_initializer_parameters(field_scope, &class.props, primary_parameter_types);

        for (property_index, property) in class.body_props.iter().enumerate() {
            let Some(field) = property.explicit_backing_field.as_ref() else {
                continue;
            };
            let selected = self
                .selected_body_declarations
                .as_ref()
                .is_none_or(|selected| selected.contains(&property.span));
            if !selected {
                continue;
            }
            let source_member = crate::libraries::SourceMember::ClassProperty {
                file: self.file_index,
                owner: declaration.0,
                property: (class.props.len() + property_index) as u32,
            };
            let stable_declaration = self.active_declarations.map(|active| {
                active
                    .class_body_property_declaration(
                        declaration,
                        u32::try_from(property_index).expect("too many class properties"),
                    )
                    .expect("active class body property has no stable declaration")
            });
            let scoped_index = properties
                .iter()
                .position(|candidate| match stable_declaration {
                    Some(stable) => candidate.stable_declaration == Some(stable),
                    None => candidate.source_member == Some(source_member),
                });
            let declared = scoped_index
                .map(|index| properties[index].ty)
                .or_else(|| {
                    stable_declaration
                        .zip(self.resolved_index)
                        .and_then(|(stable, index)| index.signature(stable))
                        .map(|signature| signature.result.get())
                })
                .filter(|ty| !ty.mentions_error() && !ty.mentions_pending());

            let property_suppression_depth = self.push_property_declaration_policies(
                field_scope,
                &property.annotations,
                &property.annotation_args,
            );
            let initializer_scope = field_scope.child(ScopeKind::Block);
            if body_local_class {
                self.declare_property_initializer_class_storage_capture(
                    &initializer_scope,
                    declaration,
                    &property.name,
                );
            }
            let checked_storage = match (&field.ty, property.init) {
                (Some(reference), _) => self.check_declaration_type(field_scope, reference),
                // kotlinc resolves the initializer against the property's public type. Pass 1
                // owns the resulting storage type; Pass 2 checks only the executable body.
                (None, Some(initializer)) => match declared {
                    Some(expected) => self.expr_expected(&initializer_scope, initializer, expected),
                    None => self.expr(&initializer_scope, initializer),
                },
                (None, None) => Ty::Error,
            };
            if let Some(initializer) = property.init {
                self.finish_executable_root(initializer);
            }
            let storage = if body_local_class || self.active_declarations.is_none() {
                checked_storage
            } else {
                self.stable_property_storage_type(stable_declaration)
                    .unwrap_or(Ty::Error)
            };
            if !storage.mentions_error() && !storage.mentions_pending() {
                self.explicit_backing_field_types
                    .insert((property.span.lo, property.span.hi), storage);
                if let Some(scoped_index) = scoped_index {
                    let scoped = &mut properties[scoped_index];
                    let declared = scoped.ty;
                    scoped.owner_storage_ty = Some(storage);
                    self.declare_scoped_property(field_scope, scoped, true);
                    if field.ty.is_none()
                        && !crate::assignable::is_subtype(
                            &crate::assignable::TyCtx::new(),
                            self,
                            storage,
                            declared,
                        )
                    {
                        self.diags.error(
                            property.span,
                            format!(
                                "backing field type of '{}' is '{}', which is not a subtype of its property type '{}'.",
                                property.name,
                                storage.source_name(),
                                declared.source_name(),
                            ),
                        );
                    }
                }
            }
            self.active_lexical_policies
                .truncate(property_suppression_depth);
        }
    }

    /// A qualified read sees an explicit backing field's type when a lexical binding of this
    /// property carries that field and the receiver's static type is exactly the declaring class.
    /// The field is loaded only when this expression is compiled into that class and the property
    /// does not dispatch (`other.a` and `this.a` are `getfield`; a local function and a lambda are
    /// too). An open `override` calls the getter even inside the class. A nested or inner class,
    /// and a non-private `inline` body whose storage type remains visible, keep the field's type
    /// and call the getter, which returns the public type and is then checked back. An effectively
    /// public-API `inline` body, a subclass value, and an inherited property stay on the public
    /// type and getter.
    pub(super) fn qualified_owner_storage_type(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        receiver_ty: Ty,
        name: &str,
    ) -> Option<Ty> {
        if !self.explicit_backing_field_type_visible() {
            return None;
        }
        let binding = scope.ancestors().find_map(|rung| {
            let local = rung.own_binding(name, Ns::Value)?.value()?;
            match local.origin {
                ReceiverFnValueOrigin::DispatchProperty {
                    owner,
                    owner_storage: true,
                    ..
                } if receiver_ty.non_null().obj_internal() == Some(owner) => Some(local),
                _ => None,
            }
        })?;
        let ReceiverFnValueOrigin::DispatchProperty {
            declared_ty,
            owner: binding_owner,
            receiver_identity,
            ..
        } = binding.origin
        else {
            return None;
        };
        let declared_owner = match self.expr_lowers.get(&expression) {
            Some(ExprLowering::MemberPropertyRead { owner, .. }) => *owner,
            _ => return None,
        };
        if declared_owner != binding_owner {
            return None;
        }
        let direct_load =
            self.direct_backing_field_load(scope, expression, true, true, receiver_identity);
        if direct_load {
            if let Some(ExprLowering::MemberPropertyRead { owner_storage, .. }) =
                self.expr_lowers.get_mut(&expression)
            {
                *owner_storage = true;
            }
            (binding.ty != declared_ty).then_some(binding.ty)
        } else if self.public_backing_type_meets(expression, self.expected) {
            None
        } else {
            (binding.ty != declared_ty).then_some(binding.ty)
        }
    }

    /// Whether an explicit backing field's narrower storage type is visible in the current body.
    /// An effectively public-API `inline` body exposes only the public property type because
    /// external callers inline it outside the declaring class and module.
    pub(super) fn explicit_backing_field_type_visible(&self) -> bool {
        !self.in_effective_public_api_inline()
    }

    /// Select the expression type and direct-field-load decision for an implicit dispatch-property
    /// read after receiver selection.
    pub(super) fn finish_dispatch_property_read(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        read: DispatchPropertyRead,
    ) -> Ty {
        let selected_dispatch_property = read.receiver.identity == read.receiver_identity;
        let direct_load = self.direct_backing_field_load(
            scope,
            expression,
            selected_dispatch_property,
            read.owner_storage,
            read.receiver_identity,
        );
        if direct_load {
            if let Some(ExprLowering::MemberPropertyRead { owner_storage, .. }) =
                self.expr_lowers.get_mut(&expression)
            {
                *owner_storage = true;
            }
        }
        let use_binding_ty = selected_dispatch_property
            && read.binding_ty != read.declared_ty
            && (!read.owner_storage
                || (self.explicit_backing_field_type_visible()
                    && (direct_load
                        || !self.public_backing_type_meets(expression, self.expected))));
        if use_binding_ty {
            // Lookup already carries the field storage type or flow-narrowed type of this exact
            // dispatch property. When calling a getter in an `internal` inline function, nested
            // class, or open override, only use the narrower field type if the public property type
            // does not already satisfy the expected type.
            read.binding_ty
        } else {
            self.receiver_property_narrowed_read_ty(
                scope,
                expression,
                read.receiver.identity,
                read.selected_ty,
            )
        }
    }

    /// Load the explicit backing field only for a dispatch binding compiled into its declaring
    /// class when the property itself does not dispatch and the body is not inlined outside that
    /// class. A nested class, a non-private `inline` body, and a non-`final` `override` call the
    /// getter.
    pub(super) fn direct_backing_field_load(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        selected_dispatch_property: bool,
        owner_storage: bool,
        receiver_identity: (usize, usize),
    ) -> bool {
        if !selected_dispatch_property
            || !owner_storage
            || !self.explicit_backing_field_type_visible()
            || self.in_non_private_inline()
        {
            return false;
        }
        let compiled_into_declaring_class = scope
            .innermost_class_receiver_identity()
            .is_none_or(|class_identity| class_identity == receiver_identity);
        compiled_into_declaring_class && self.backing_field_property_loads_directly(expression)
    }

    /// Whether the selected property's access is a field load rather than a dispatched getter.
    /// The read's record chooses one declaration. A body-local class property uses that source
    /// property. Any other stable declaration uses its published header. A miss on the chosen
    /// path is a frontend error and stays a getter. Only modifiers that do not dispatch take
    /// the field load.
    fn backing_field_property_loads_directly(&mut self, expression: ExprId) -> bool {
        let selected = match self.expr_lowers.get(&expression) {
            Some(ExprLowering::MemberPropertyRead {
                stable_declaration,
                source_member,
                owner,
                ..
            }) => Some((*stable_declaration, *source_member, *owner)),
            _ => None,
        };
        let Some((stable_declaration, source_member, owner)) = selected else {
            return self.reject_backing_field_load(
                expression,
                "explicit backing field read has no selected property declaration.",
            );
        };
        if self.is_body_local_class_property(source_member) {
            return self.body_local_source_property_load(expression, source_member, owner);
        }
        let Some(declaration) = stable_declaration else {
            return self.reject_backing_field_load(
                expression,
                "explicit backing field read has no selected property declaration.",
            );
        };
        match self.published_backing_field_load(declaration, owner) {
            PublishedBackingFieldLoad::Loads(loads_directly) => loads_directly,
            PublishedBackingFieldLoad::UnknownOwner => self.reject_backing_field_load(
                expression,
                "explicit backing field owner is neither a class nor an interface.",
            ),
            PublishedBackingFieldLoad::NoHeader => self.reject_backing_field_load(
                expression,
                "explicit backing field property has no declaration header.",
            ),
        }
    }

    fn reject_backing_field_load(&mut self, expression: ExprId, message: &str) -> bool {
        self.diags.error(self.span(expression), message);
        false
    }

    /// The published header's field-load decision, or why it cannot be made.
    fn published_backing_field_load(
        &self,
        declaration: crate::fir::DeclarationId,
        owner: TypeName,
    ) -> PublishedBackingFieldLoad {
        let Some(header) = self
            .resolved_index
            .and_then(|index| index.declaration_header(declaration))
        else {
            return PublishedBackingFieldLoad::NoHeader;
        };
        let Some(in_interface) = self.classifier_is_interface(owner) else {
            return PublishedBackingFieldLoad::UnknownOwner;
        };
        let value_class = self.ty_is_value_class(Ty::obj_name(owner));
        PublishedBackingFieldLoad::Loads(
            !crate::ir::IrPropertyModifiers::from_declaration_flags(
                header.flags,
                header.visibility,
                in_interface,
            )
            .dispatches(value_class, header.visibility),
        )
    }

    /// Whether this read recorded a class property declared in a function or an anonymous object.
    fn is_body_local_class_property(
        &self,
        source_member: Option<crate::libraries::SourceMember>,
    ) -> bool {
        let Some(crate::libraries::SourceMember::ClassProperty {
            file, owner: class, ..
        }) = source_member
        else {
            return false;
        };
        if file != self.file_index {
            return false;
        }
        let class_id = DeclId(class);
        self.file.is_local_declaration(class_id)
            || self
                .anonymous_lexical_scope
                .belongs_to_anonymous_subtree(class_id)
    }

    /// The field-load decision for a body-local class property the read already recorded.
    /// A property that record cannot resolve is a frontend error and stays a getter.
    fn body_local_source_property_load(
        &mut self,
        expression: ExprId,
        source_member: Option<crate::libraries::SourceMember>,
        owner: TypeName,
    ) -> bool {
        let Some(crate::libraries::SourceMember::ClassProperty {
            owner: class,
            property,
            ..
        }) = source_member
        else {
            return self.reject_backing_field_load(
                expression,
                "explicit backing field property has no declaration header.",
            );
        };
        let class_id = DeclId(class);
        let decided = match self.file.decl(class_id) {
            Decl::Class(class) => (property as usize)
                .checked_sub(class.props.len())
                .and_then(|index| class.body_props.get(index))
                .map(|property| {
                    (
                        crate::fir::header::property_flags::from_property(
                            self.file, property, None,
                        ),
                        class.is_interface(),
                        property.visibility,
                    )
                }),
            _ => None,
        };
        let Some((flags, in_interface, visibility)) = decided else {
            return self.reject_backing_field_load(
                expression,
                "explicit backing field property has no declaration header.",
            );
        };
        let value_class = self.ty_is_value_class(Ty::obj_name(owner));
        !crate::ir::IrPropertyModifiers::from_declaration_flags(flags, visibility, in_interface)
            .dispatches(value_class, visibility)
    }

    /// The narrower backing-field type visible at the declaration site, if this scope belongs to
    /// the declaring class. A recursively collected inherited property never satisfies that exact
    /// owner check.
    pub(super) fn visible_owner_storage_type(
        &self,
        scope: &CheckerScope<'_>,
        property: &ScopedProperty,
        owner_storage_visible: bool,
    ) -> Option<Ty> {
        if !owner_storage_visible || !self.explicit_backing_field_type_visible() {
            return None;
        }
        let declaring_class = scope
            .innermost_class_receiver_identity()
            .and_then(|identity| {
                self.implicit_receivers(scope)
                    .into_iter()
                    .find(|receiver| receiver.identity == identity)
                    .and_then(|receiver| receiver.ty.non_null().obj_internal())
            });
        if declaring_class != Some(property.owner) {
            return None;
        }
        // While the field initializer is being determined, its type is the pending marker. The
        // property's already-known public type remains usable, so do not leak that marker.
        property
            .owner_storage_ty
            .filter(|storage| !storage.mentions_pending())
    }

    pub(super) fn refine_nested_backing_field_read(
        &self,
        expression: Option<ExprId>,
        receiver_ty: Ty,
        selected: Ty,
        expected: Option<Ty>,
    ) -> Ty {
        let Some(expression) = expression else {
            return selected;
        };
        let Some(storage) = self.nested_explicit_backing_field_read_type(expression, receiver_ty)
        else {
            return selected;
        };
        // A use the public type already satisfies keeps that type. The getter returns it, so
        // lowering emits no cast. A member of the field, or a use that needs the field type,
        // sees the narrower type and the getter result is checked back.
        if self.public_backing_type_meets(expression, expected) {
            selected
        } else {
            storage
        }
    }

    fn public_backing_type_meets(&self, expression: ExprId, expected: Option<Ty>) -> bool {
        let Some(expected) = expected.filter(|expected| !expected.mentions_error()) else {
            return false;
        };
        let Some(ExprLowering::MemberPropertyRead { declaration_ty, .. }) =
            self.expr_lowers.get(&expression)
        else {
            return false;
        };
        crate::assignable::is_subtype(
            &crate::assignable::TyCtx::new(),
            self,
            *declaration_ty,
            expected,
        )
    }

    /// A nested or inner class calls the getter, which returns the public type, and is still
    /// typed as the explicit backing field. Member selection (`offset.value =`) therefore sees
    /// the field type. The declaring class itself keeps the dispatch binding's field load, and a
    /// value that is merely of that class — or a subclass — stays on the public type. An
    /// extension receiver or a receiver lambda sees the field type only inside the declaring
    /// class; outside it, the public type is what the getter returns.
    pub(super) fn nested_explicit_backing_field_read_type(
        &self,
        expression: ExprId,
        receiver_ty: Ty,
    ) -> Option<Ty> {
        if !self.explicit_backing_field_type_visible() {
            return None;
        }
        let owner = receiver_ty.non_null().obj_internal()?;
        let ExprLowering::MemberPropertyRead {
            owner: declared_owner,
            stable_declaration,
            declaration_ty,
            owner_storage,
            ..
        } = self.expr_lowers.get(&expression)?
        else {
            return None;
        };
        if *owner_storage || *declared_owner != owner {
            return None;
        }
        let storage = self.stable_property_storage_type(*stable_declaration)?;
        if storage == *declaration_ty || storage.mentions_error() || storage.mentions_pending() {
            return None;
        }
        // The receiver of this read is implicit, so its type alone does not prove the read is
        // inside the class: a top-level extension and a receiver lambda outside the class are
        // also implicit receivers of `owner`. The field type stays with a lexically enclosing
        // classifier.
        self.lexical_source_class_names()
            .contains(&owner)
            .then_some(storage)
    }
}
