//! Access-specific selection of properties declared by a classifier in the active bounded body.
//!
//! These declarations are not yet present in the immutable module provider. The overlay still
//! consumes the same provider-normalized accessor availability as ordinary member selection.

use super::lexical_receivers::{lexical_context_receiver, lexical_receiver_declaration};
use super::*;
use crate::types::PropertyAnnotationSite;

#[cfg(test)]
mod tests;

/// A property declared by a classifier in the active bounded body, checked before the module
/// provider can publish it.
#[derive(Clone)]
pub(super) struct CheckedLocalProperty {
    pub(super) ty: Ty,
    pub(super) owner: TypeName,
    pub(super) mutable: bool,
    pub(super) visibility: Visibility,
    pub(super) interface: bool,
    pub(super) source_member: crate::libraries::SourceMember,
    pub(super) stable_declaration: Option<crate::fir::DeclarationId>,
    pub(super) deprecated_hidden: bool,
    pub(super) accessor_availability: crate::libraries::PropertyAccessorAvailability,
    /// The checked types of the property's context parameters, in declaration order. Every
    /// access selects a scope value for each of them, as for a provider property.
    pub(super) context_params: Vec<Ty>,
    /// Whether two reads can differ, from the declaration header like any provider property.
    pub(super) read_stability: crate::libraries::PropertyReadStability,
}

/// The checked properties of the classifiers declared in the active bounded body.
pub(super) type BodyLocalProperties = HashMap<(TypeName, String), CheckedLocalProperty>;

impl CheckedLocalProperty {
    fn readable(&self) -> bool {
        !self.deprecated_hidden && self.accessor_availability.getter
    }

    fn write_selectable(&self) -> bool {
        !self.deprecated_hidden && (!self.mutable || self.accessor_availability.setter)
    }
}

/// The source identity and interface role of one body-local property publication.
pub(super) struct DeferredBodyProperty {
    pub(super) source_member: crate::libraries::SourceMember,
    pub(super) stable_declaration: Option<crate::fir::DeclarationId>,
    pub(super) interface: bool,
}

/// Checked constructor-property facts installed into the body-local overlay.
pub(super) struct ConstructorPropertyFacts {
    pub(super) owner: TypeName,
    pub(super) source_member: crate::libraries::SourceMember,
    pub(super) stable_declaration: Option<crate::fir::DeclarationId>,
    pub(super) stable_fact: Option<(crate::fir::DeclarationId, bool)>,
    pub(super) checked: Ty,
}

/// The shape recorded for one checked body-local property.
struct RecordedLocalProperty {
    has_receiver: bool,
    mutable: bool,
    visibility: Visibility,
    source_member: crate::libraries::SourceMember,
    stable_declaration: Option<crate::fir::DeclarationId>,
    ty: Ty,
    interface: bool,
    /// The checked context parameter types, or `None` when the declaration has context parameters
    /// this recording did not check; an earlier recording of the same declaration then supplies
    /// them, and without one the property stays out of the overlay.
    context_params: Option<Vec<Ty>>,
}

impl Checker<'_> {
    /// The type of a member extension property that states none: its expression getter's, typed
    /// where the accessor runs, with the extension receiver and context parameters in scope.
    fn infer_member_extension_getter(
        &mut self,
        header_scope: &CheckerScope<'_>,
        property: &PropDecl,
        (receiver_ref, receiver): (&TypeRef, Ty),
        context_types: &[Ty],
    ) -> Ty {
        let Some(FunBody::Expr(getter)) = property.getter else {
            return Ty::Error;
        };
        let context_receivers = property
            .context_params
            .iter()
            .zip(context_types)
            .map(|(parameter, &ty)| lexical_context_receiver(self.file, parameter, ty))
            .collect::<Vec<_>>();
        let accessor_scope = header_scope.declaration_function_child_with_context(
            Some(receiver),
            Some(lexical_receiver_declaration(self.file, receiver_ref)),
            &context_receivers,
        );
        for context in &context_receivers {
            if let Some(name) = context.name() {
                self.declare(&accessor_scope, name, context.ty, false);
                self.record_context_declaration(&accessor_scope, name, context);
            }
        }
        let dispatch_extension_receiver = self.this_extension_receiver;
        self.this_labels.push((
            property.name.clone(),
            receiver,
            false,
            Some(ReceiverDeclarationRole::Extension(receiver_ref.span)),
        ));
        self.extension_receiver_labels
            .push((self.this_labels.len() - 1, receiver_ref.span));
        self.this_extension_receiver = Some(receiver_ref.span);
        // What the property and its getter suppress or opt into covers this check of the body.
        let policy_depth = self.push_property_declaration_policies(
            header_scope,
            &property.annotations,
            &property.annotation_args,
        );
        self.push_accessor_policies(header_scope, property, PropertyAnnotationSite::Getter);
        let inferred = self.expr(&accessor_scope, getter);
        self.active_lexical_policies.truncate(policy_depth);
        self.extension_receiver_labels.pop();
        self.this_labels.pop();
        self.this_extension_receiver = dispatch_extension_receiver;
        self.inferred_declaration_value_ty(getter, inferred)
    }

    /// Retry unresolved inferred local-property signatures after direct nested classifiers publish
    /// their checked members. It owns receiver-less properties such as `val value = Inner().x`,
    /// which cannot be inferred on the first sweep when `Inner.x` is body-local. This fixpoint keeps
    /// every result in the active checker's stable declaration overlay; no syntax or side table
    /// survives the unit.
    pub(super) fn retry_body_local_properties_after_nested(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: DeclId,
        class: &ClassDecl,
        properties: &mut [ScopedProperty],
    ) {
        let property_scope = scope.child(ScopeKind::Block);
        for property in properties.iter() {
            if property.ty != Ty::Error {
                self.declare_scoped_property(&property_scope, property, false);
            }
        }
        let primary_parameter_count = class.props.len();
        let primary_parameter_types = self
            .checked_primary_constructor_shapes(Some(class))
            .filter(|parameters| parameters.len() == primary_parameter_count)
            .map(|parameters| parameters.into_iter().map(|(ty, _)| ty).collect::<Vec<_>>())
            .unwrap_or_else(|| {
                class
                    .props
                    .iter()
                    .map(|parameter| self.type_ref_ty(&property_scope, &parameter.ty))
                    .collect()
            });
        self.declare_initializer_parameters(&property_scope, &class.props, primary_parameter_types);
        self.check_initializers_declaring_unsolved_members(&property_scope, class);

        loop {
            let mut progressed = false;
            for (property_index, property) in class.body_props.iter().enumerate() {
                if property.declared_ty().is_some() || property.receiver.is_some() {
                    continue;
                }
                let source_member = crate::libraries::SourceMember::ClassProperty {
                    file: self.file_index,
                    owner: declaration.0,
                    property: (class.props.len() + property_index) as u32,
                };
                // Prefer the exact coordinate; the name fallback is only for a transient view.
                let exact = properties
                    .iter()
                    .position(|candidate| candidate.source_member == Some(source_member));
                let unresolved = match exact {
                    Some(index) => (properties[index].ty == Ty::Error).then_some(index),
                    None => properties.iter().position(|candidate| {
                        candidate.ty == Ty::Error && candidate.name == property.name
                    }),
                };
                let Some(unresolved) = unresolved else {
                    continue;
                };
                // What the property's annotations allow holds here too: these diagnostics are
                // not retracted by its own later check.
                let policies = self.push_property_declaration_policies(
                    &property_scope,
                    &property.annotations,
                    &property.annotation_args,
                );
                let inferred = if let Some(delegate) = property.delegate {
                    self.delegated_body_property_ty(
                        &property_scope,
                        declaration,
                        class,
                        property,
                        delegate,
                    )
                } else {
                    let expression = property.init.or(match property.getter.as_ref() {
                        Some(FunBody::Expr(getter)) => Some(*getter),
                        Some(FunBody::Block(_) | FunBody::None) | None => None,
                    });
                    expression.map_or(Ty::Error, |expression| {
                        let inferred = self.expr(&property_scope, expression);
                        self.inferred_declaration_value_ty(expression, inferred)
                    })
                };
                self.active_lexical_policies.truncate(policies);
                if inferred == Ty::Error || inferred.mentions_pending() {
                    continue;
                }
                let stable_declaration = self
                    .resolved_index
                    .and_then(|index| {
                        let owner = self
                            .active_classifier_internal(declaration, class)
                            .and_then(|owner| index.classifier_declaration(owner))?;
                        index.owned_declaration(
                            owner,
                            crate::fir::DeclarationKind::Property,
                            u32::try_from(primary_parameter_count + property_index)
                                .expect("too many local class properties"),
                        )
                    })
                    .or(properties[unresolved].stable_declaration);
                self.property_decl_types
                    .insert((property.span.lo, property.span.hi), inferred);
                self.record_checked_source_member_result(
                    source_member,
                    stable_declaration,
                    inferred,
                );
                let scoped = &mut properties[unresolved];
                debug_assert_eq!(scoped.ty, Ty::Error);
                scoped.ty = inferred;
                if scoped.owner_storage_ty == Some(Ty::Error) {
                    scoped.owner_storage_ty = Some(inferred);
                }
                self.declare_scoped_property(&property_scope, scoped, false);
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
    }

    /// The type `delegate`'s `getValue` gives a property of `class` that writes none, selected
    /// with the class as the dispatch receiver as the property's own check selects it.
    fn delegated_body_property_ty(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: DeclId,
        class: &ClassDecl,
        property: &PropDecl,
        delegate: ExprId,
    ) -> Ty {
        let Some(owner) = self.active_classifier_internal(declaration, class) else {
            return Ty::Error;
        };
        let Some(receiver) = self
            .implicit_receivers(scope)
            .into_iter()
            .find(|receiver| receiver.ty.obj_internal() == Some(owner))
            .map(|receiver| receiver.ty)
        else {
            return Ty::Error;
        };
        let mut site = DelegateConventionSite::of(
            property,
            Some(receiver),
            None,
            self.file.language.reference,
        );
        let anonymous = self
            .file
            .anonymous_object_classes
            .values()
            .any(|&object| object == declaration);
        site.dispatch_diagnostic_name = Some(if anonymous {
            crate::fir::ResolvedDelegateDispatchName::Anonymous
        } else {
            crate::fir::ResolvedDelegateDispatchName::Source(
                class_declaration_label(&class.name).into(),
            )
        });
        let (_, result) =
            self.check_delegate_getvalue(scope, delegate, receiver, receiver, None, &mut site);
        result.map_or(Ty::Error, inferred_declaration_ty)
    }

    /// Check each inferred property's initializer that declares an anonymous object with a member
    /// whose result is still to be inferred from its body. The class's methods may read that
    /// member, and it is not on demand from them: an object's members are only checked where the
    /// object is constructed. Such a member can depend on a nested classifier, so this runs once
    /// those are checked.
    fn check_initializers_declaring_unsolved_members(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
    ) {
        let anonymous = self
            .file
            .anonymous_object_classes
            .keys()
            .copied()
            .collect::<crate::fx_hash::HashSet<_>>();
        for property in &class.body_props {
            if property.declared_ty().is_some() || property.receiver.is_some() {
                continue;
            }
            let Some(expression) = property.init.or(match property.getter.as_ref() {
                Some(FunBody::Expr(getter)) => Some(*getter),
                Some(FunBody::Block(_) | FunBody::None) | None => None,
            }) else {
                continue;
            };
            let mut constructions = crate::fx_hash::HashSet::default();
            super::record_expression_targets(
                self.file,
                &anonymous,
                [expression],
                &mut constructions,
            );
            if constructions
                .into_iter()
                .any(|construction| self.declares_unsolved_member(&anonymous, construction))
            {
                let policies = self.push_property_declaration_policies(
                    scope,
                    &property.annotations,
                    &property.annotation_args,
                );
                self.expr(scope, expression);
                self.active_lexical_policies.truncate(policies);
            }
        }
    }

    /// Whether the object `construction` declares, or one its properties declare, has a member
    /// whose result the module signatures do not carry.
    fn declares_unsolved_member(
        &self,
        anonymous: &crate::fx_hash::HashSet<ExprId>,
        construction: ExprId,
    ) -> bool {
        let Some(&declaration) = self.file.anonymous_object_classes.get(&construction) else {
            return false;
        };
        let Decl::Class(class) = self.file.decl(declaration) else {
            return false;
        };
        let owner = self.active_classifier_internal(declaration, class);
        let unsolved_method = class.methods.iter().enumerate().any(|(index, method)| {
            method.ret.is_none()
                && !self.has_finalized_signature(self.member_declaration(declaration, owner, index))
        });
        unsolved_method
            || class
                .body_props
                .iter()
                .enumerate()
                .any(|(index, property)| {
                    let stable = self.active_declarations.and_then(|active| {
                        active.class_body_property_declaration(
                            declaration,
                            u32::try_from(index).expect("too many class properties"),
                        )
                    });
                    if property.declared_ty().is_none() && !self.has_finalized_signature(stable) {
                        return true;
                    }
                    let Some(initializer) = property.init else {
                        return false;
                    };
                    let mut nested = crate::fx_hash::HashSet::default();
                    super::record_expression_targets(
                        self.file,
                        anonymous,
                        [initializer],
                        &mut nested,
                    );
                    nested
                        .into_iter()
                        .any(|construction| self.declares_unsolved_member(anonymous, construction))
                })
    }

    /// Install one deferred explicit body-property header before nested classifiers and sibling
    /// methods are checked. The active overlay is the same normalized candidate boundary used by
    /// ordinary selection; no declaration is published to the immutable module index here.
    /// Returns whether an ordinary (non-extension) property was added to `properties`.
    pub(super) fn register_deferred_body_property(
        &mut self,
        scope: &CheckerScope<'_>,
        owner: Option<TypeName>,
        property: &PropDecl,
        publication: DeferredBodyProperty,
        properties: &mut Vec<ScopedProperty>,
    ) -> bool {
        let DeferredBodyProperty {
            source_member,
            stable_declaration,
            interface,
        } = publication;
        if !self.has_deferred_local_header(stable_declaration) {
            return false;
        }
        let Some(owner) = owner else {
            return false;
        };
        if property.receiver.is_some() {
            return self.record_deferred_member_extension_property(
                scope,
                owner,
                property,
                publication,
                None,
            );
        }
        let Some(declared) = property.declared_ty() else {
            return false;
        };
        // Generic property candidates require their own argument-selection shape. They never
        // enter the receiver-less overlay until that normalized shape exists.
        if !property.type_params.is_empty() {
            return false;
        }
        let checked = self.check_declaration_type(scope, declared);
        if checked.mentions_error() || checked.mentions_pending() {
            return false;
        }
        if !property.context_params.is_empty() {
            return self.register_deferred_context_body_property(
                scope,
                owner,
                property,
                DeferredBodyProperty {
                    source_member,
                    stable_declaration,
                    interface,
                },
                checked,
            );
        }
        self.property_decl_types
            .insert((property.span.lo, property.span.hi), checked);
        self.record_checked_local_property(
            owner,
            property,
            source_member,
            stable_declaration,
            checked,
            interface,
        );
        let checked_property = ScopedProperty {
            name: property.name.clone(),
            ty: checked,
            owner_storage_ty: None,
            is_var: property.is_var,
            owner,
            dispatch_receiver_identity: self
                .implicit_receivers(scope)
                .into_iter()
                .find(|receiver| receiver.ty.obj_internal() == Some(owner))
                .map(|receiver| receiver.identity),
            class_storage: None,
            source_visible: true,
            source_member: Some(source_member),
            stable_declaration,
        };
        let index = if let Some(index) = stable_declaration.and_then(|declaration| {
            properties
                .iter()
                .position(|candidate| candidate.stable_declaration == Some(declaration))
        }) {
            properties[index] = checked_property;
            index
        } else {
            properties.push(checked_property);
            properties.len() - 1
        };
        let checked = &properties[index];
        self.declare_scoped_property(scope, checked, false);
        true
    }

    /// Record a deferred body-local member-extension property into the active overlay from its
    /// explicit type or, once an expression getter or delegate finishes checking, its inferred type.
    pub(super) fn record_deferred_member_extension_property(
        &mut self,
        scope: &CheckerScope<'_>,
        owner: TypeName,
        property: &PropDecl,
        publication: DeferredBodyProperty,
        inferred_result: Option<Ty>,
    ) -> bool {
        let DeferredBodyProperty {
            source_member,
            stable_declaration,
            ..
        } = publication;
        if !self.has_deferred_local_header(stable_declaration) {
            return false;
        }
        let Some(receiver_ref) = property.receiver.as_ref() else {
            return false;
        };
        let (deprecated_hidden, accessor_availability) =
            self.checked_property_availability(stable_declaration, Some(property));
        let header_scope = scope.child(ScopeKind::Function { receiver: None });
        let visible = header_scope.visible_tparams();
        let type_parameters = visible
            .symbolic_extended_with(
                &property.type_params,
                &property.type_param_bounds,
                &|name| self.select_classifier(&header_scope, name).found(),
            )
            .alpha_renamed_declaration(
                &property.type_params,
                self.compilation_id,
                self.file_index,
                property.span.lo,
            );
        header_scope.declare_tparams(&property.type_params, &type_parameters, |name| {
            property.reified_type_params.contains(name)
        });
        let receiver = self.check_declaration_type(&header_scope, receiver_ref);
        let context_params = property
            .context_params
            .iter()
            .map(|parameter| {
                semantic_value_parameter_ty(
                    self.check_declaration_type(&header_scope, &parameter.ty),
                    parameter.is_vararg,
                )
            })
            .collect::<Vec<_>>();
        let result = match inferred_result {
            Some(inferred) => inferred,
            None => match property.declared_ty() {
                Some(declared) => self.check_declaration_type(&header_scope, declared),
                None => {
                    let inferred = self.infer_member_extension_getter(
                        &header_scope,
                        property,
                        (receiver_ref, receiver),
                        &context_params,
                    );
                    // The declaration stated no type, so this one is its signature's.
                    if inferred != Ty::Error && !inferred.mentions_pending() {
                        self.property_decl_types
                            .insert((property.span.lo, property.span.hi), inferred);
                        self.record_checked_source_member_result(
                            source_member,
                            stable_declaration,
                            inferred,
                        );
                    }
                    inferred
                }
            },
        };
        let type_params = property
            .type_params
            .iter()
            .map(|source| {
                type_parameters
                    .bound(source)
                    .ty_param_name()
                    .map(crate::types::TyParamName::new)
            })
            .collect::<Option<Vec<_>>>();
        let formal_bounds = property
            .type_params
            .iter()
            .map(|source| {
                property
                    .type_param_bounds
                    .iter()
                    .filter(|(parameter, _)| parameter == source)
                    .map(|(_, bound)| self.check_declaration_type(&header_scope, bound))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let type_param_bounds = formal_bounds
            .iter()
            .map(|bounds| {
                bounds
                    .first()
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")))
            })
            .collect::<Vec<_>>();
        let Some(type_params) = type_params else {
            return false;
        };
        if std::iter::once(receiver)
            .chain(std::iter::once(result))
            .chain(context_params.iter().copied())
            .chain(formal_bounds.iter().flatten().copied())
            .any(|ty| ty.mentions_error() || ty.mentions_pending())
        {
            return false;
        }
        self.record_checked_local_member_extension_property(
            owner,
            &property.name,
            member_extension_properties::MemberExtPropSig {
                receiver,
                ret: result,
                context_params,
                context_param_names: property
                    .context_params
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
                context_parameter_identities: Vec::new(),
                type_params,
                type_param_bounds,
                formal_bounds,
                is_var: property.is_var,
                is_abstract: property.is_abstract,
                visibility: property.visibility,
                setter_visibility: property.is_var.then(|| {
                    property
                        .setter
                        .as_ref()
                        .and_then(|setter| setter.visibility)
                        .unwrap_or(property.visibility)
                }),
                annotations: Vec::new(),
                deprecated_hidden,
                accessor_availability,
                stable_declaration,
                source_member: Some(source_member),
                getter: None,
                setter: None,
            },
        );
        false
    }

    /// A receiver-less body property with context parameters enters the overlay with its checked
    /// context types, which every access selects scope values for. It is never a scoped
    /// property: an implicit-receiver access selects it through the same overlay member read.
    fn register_deferred_context_body_property(
        &mut self,
        scope: &CheckerScope<'_>,
        owner: TypeName,
        property: &PropDecl,
        publication: DeferredBodyProperty,
        checked: Ty,
    ) -> bool {
        let context_params = property
            .context_params
            .iter()
            .map(|parameter| {
                semantic_value_parameter_ty(
                    self.check_declaration_type(scope, &parameter.ty),
                    parameter.is_vararg,
                )
            })
            .collect::<Vec<_>>();
        if context_params
            .iter()
            .any(|ty| ty.mentions_error() || ty.mentions_pending())
        {
            return false;
        }
        self.property_decl_types
            .insert((property.span.lo, property.span.hi), checked);
        self.record_checked_local_property_shape(
            owner,
            &property.name,
            RecordedLocalProperty {
                has_receiver: false,
                mutable: property.is_var,
                visibility: property.visibility,
                source_member: publication.source_member,
                stable_declaration: publication.stable_declaration,
                ty: checked,
                interface: publication.interface,
                context_params: Some(context_params),
            },
        );
        false
    }

    pub(super) fn record_checked_local_member_extension_property(
        &mut self,
        owner: TypeName,
        name: &str,
        property: member_extension_properties::MemberExtPropSig,
    ) {
        let declarations = self
            .checked_local_member_extension_properties
            .entry(owner)
            .or_default()
            .entry(name.to_owned())
            .or_default();
        if let Some(existing) = declarations
            .iter_mut()
            .find(|existing| existing.stable_declaration == property.stable_declaration)
        {
            *existing = property;
        } else {
            declarations.push(property);
        }
    }

    /// Add the checked constructor-property view required while a body-local classifier has no
    /// provider header of its own. An active declaration may enter this overlay only when the
    /// exact stable property role is explicitly deferred; a finalized missing provider fact is a
    /// publication failure. Legacy checking retains its pre-stable-inventory path.
    pub(super) fn append_authoritative_constructor_property_overlay(
        &self,
        scope: &CheckerScope<'_>,
        properties: &mut Vec<ScopedProperty>,
        property: &PropParam,
        facts: ConstructorPropertyFacts,
    ) -> bool {
        let ConstructorPropertyFacts {
            owner,
            source_member,
            stable_declaration,
            stable_fact,
            checked,
        } = facts;
        let authorized = self.active_declarations.is_none()
            || stable_fact.is_some_and(|(declaration, finalized)| {
                !finalized && Some(declaration) == stable_declaration
            });
        if !authorized {
            return false;
        }
        properties.push(ScopedProperty {
            name: property.name.clone(),
            ty: checked,
            owner_storage_ty: None,
            is_var: property.is_var,
            owner,
            dispatch_receiver_identity: self
                .implicit_receivers(scope)
                .into_iter()
                .find(|receiver| receiver.ty.obj_internal() == Some(owner))
                .map(|receiver| receiver.identity),
            class_storage: None,
            source_visible: true,
            source_member: Some(source_member),
            stable_declaration,
        });
        true
    }

    fn record_checked_local_property_shape(
        &mut self,
        owner: TypeName,
        name: &str,
        recorded: RecordedLocalProperty,
    ) {
        let RecordedLocalProperty {
            has_receiver,
            mutable,
            visibility,
            source_member,
            stable_declaration,
            ty,
            interface,
            context_params,
        } = recorded;
        if has_receiver || ty.mentions_error() || ty.mentions_pending() {
            return;
        }
        let key = (owner, name.to_owned());
        let Some(context_params) = context_params.or_else(|| {
            self.checked_local_properties
                .get(&key)
                .filter(|existing| {
                    existing.stable_declaration == stable_declaration
                        && !existing.context_params.is_empty()
                })
                .map(|existing| existing.context_params.clone())
        }) else {
            return;
        };
        let (deprecated_hidden, accessor_availability) =
            self.checked_property_availability(stable_declaration, None);
        let read_stability = stable_declaration
            .and_then(|declaration| self.resolved_index?.declaration_header(declaration))
            .map_or(
                crate::libraries::PropertyReadStability::Unstable,
                |header| {
                    crate::fir::member_property_read_stability(
                        header.flags,
                        interface,
                        !context_params.is_empty(),
                    )
                },
            );
        self.checked_local_properties.insert(
            key,
            CheckedLocalProperty {
                ty,
                owner,
                mutable,
                visibility,
                interface,
                source_member,
                stable_declaration,
                deprecated_hidden,
                accessor_availability,
                context_params,
                read_stability,
            },
        );
    }

    /// Normalize source availability while the stable property and accessor identities are in
    /// hand. Both ordinary and member-extension overlays consume this fact without reopening
    /// syntax or treating active declarations differently from provider declarations.
    fn checked_property_availability(
        &self,
        stable_declaration: Option<crate::fir::DeclarationId>,
        active_property: Option<&PropDecl>,
    ) -> (bool, crate::libraries::PropertyAccessorAvailability) {
        let published_hidden = |declaration| {
            self.resolved_index.is_some_and(|index| {
                index
                    .declaration_applied_annotations(declaration)
                    .iter()
                    .any(crate::types::ResolvedAnnotation::is_deprecated_hidden)
            })
        };
        let active_hidden = |annotation: &crate::ast::AnnotationRef| {
            self.applied_annotations
                .get(&(annotation.span.lo, annotation.span.hi))
                .is_some_and(|application| application.facts.deprecated_hidden)
        };
        let deprecated_hidden = stable_declaration.is_some_and(published_hidden)
            || active_property
                .is_some_and(|property| property.annotations.iter().any(active_hidden));
        let accessor_available = |sibling, active: Option<&[crate::ast::AccessorAnnotation]>| {
            stable_declaration
                .and_then(|declaration| {
                    self.resolved_index?.owned_declaration(
                        declaration,
                        crate::fir::DeclarationKind::Accessor,
                        sibling,
                    )
                })
                .is_none_or(|accessor| !published_hidden(accessor))
                && active.is_none_or(|annotations| {
                    !annotations
                        .iter()
                        .any(|entry| active_hidden(&entry.annotation))
                })
        };
        (
            deprecated_hidden,
            crate::libraries::PropertyAccessorAvailability {
                getter: accessor_available(
                    0,
                    active_property.map(|property| property.getter_annotations.as_slice()),
                ),
                setter: accessor_available(
                    1,
                    active_property
                        .and_then(|property| property.setter.as_ref())
                        .map(|setter| setter.annotations.as_slice()),
                ),
            },
        )
    }

    pub(super) fn record_checked_local_property(
        &mut self,
        owner: TypeName,
        property: &PropDecl,
        source_member: crate::libraries::SourceMember,
        stable_declaration: Option<crate::fir::DeclarationId>,
        ty: Ty,
        interface: bool,
    ) {
        self.record_checked_local_property_shape(
            owner,
            &property.name,
            RecordedLocalProperty {
                has_receiver: property.receiver.is_some(),
                mutable: property.is_var,
                visibility: property.visibility,
                source_member,
                stable_declaration,
                ty,
                interface,
                context_params: property.context_params.is_empty().then(Vec::new),
            },
        );
    }

    pub(super) fn record_checked_local_constructor_property(
        &mut self,
        owner: TypeName,
        property: &PropParam,
        source_member: crate::libraries::SourceMember,
        stable_declaration: Option<crate::fir::DeclarationId>,
        ty: Ty,
        interface: bool,
    ) {
        if !property.is_property {
            return;
        }
        self.record_checked_local_property_shape(
            owner,
            &property.name,
            RecordedLocalProperty {
                has_receiver: false,
                mutable: property.is_var,
                visibility: property.visibility,
                source_member,
                stable_declaration,
                ty,
                interface,
                context_params: Some(Vec::new()),
            },
        );
    }

    /// The first available property declaration published by a classifier in the active bounded
    /// body. Reads and writes use the same overlay but independently select their accessor.
    pub(super) fn checked_body_local_property(
        &self,
        receiver: Ty,
        name: &str,
    ) -> Option<&CheckedLocalProperty> {
        self.checked_body_local_property_where(receiver, name, CheckedLocalProperty::readable)
    }

    pub(super) fn checked_body_local_property_for_write(
        &self,
        receiver: Ty,
        name: &str,
    ) -> Option<&CheckedLocalProperty> {
        self.checked_body_local_property_where(
            receiver,
            name,
            CheckedLocalProperty::write_selectable,
        )
    }

    fn checked_body_local_property_where(
        &self,
        receiver: Ty,
        name: &str,
        available: impl Fn(&CheckedLocalProperty) -> bool,
    ) -> Option<&CheckedLocalProperty> {
        std::iter::once((receiver.non_null(), false))
            .chain(
                self.body_local_supertypes(receiver)
                    .into_iter()
                    .map(|supertype| (supertype, true)),
            )
            .filter_map(|(candidate, inherited)| {
                let owner = candidate.kotlin_class_internal()?;
                let property = self
                    .checked_local_properties
                    .get(&(owner, name.to_string()))?;
                (available(property)
                    && (!inherited
                        || crate::symbol_resolver::member_is_inheritable(property.visibility)))
                .then_some(property)
            })
            .next()
    }
}

impl Checker<'_> {
    /// A reference to a member property of a classifier declared in the active bounded body takes
    /// its type from the checked declaration, as a read of that property does: the provider's
    /// model of the classifier does not type it until the body is finalized.
    pub(super) fn typed_body_local_property_ref(
        &self,
        receiver: Ty,
        property: Option<crate::symbol_resolver::ResolvedPropertyRef>,
    ) -> Option<crate::symbol_resolver::ResolvedPropertyRef> {
        let mut property = property?;
        self.type_body_local_property_ref(receiver, &mut property);
        Some(property)
    }

    /// The context arguments an access to the checked body-local `local` selects at this site,
    /// published with the provider's view of the declaration at its checked types. `Ok(None)` for a
    /// property without context parameters; a scope without a value for one of them is
    /// `MissingContext`, and a declaration the provider does not publish `UnpublishedLocalProperty`.
    pub(super) fn body_local_property_context_access(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
        local: &CheckedLocalProperty,
    ) -> Result<Option<Box<ResolvedPropertyAccess>>, PropertyReadAmbiguity> {
        if local.context_params.is_empty() {
            return Ok(None);
        }
        let mut property = self
            .resolver()
            .select_member_property_applicable_where(receiver.non_null(), name, |property| {
                (property.stable_declaration == local.stable_declaration)
                    .then_some((true, property.context_count))
            })
            .and_then(|selected| selected.property)
            .ok_or(PropertyReadAmbiguity::UnpublishedLocalProperty)?;
        let context_args = self
            .select_context_arguments_with_types(scope, &local.context_params)
            .map_err(|missing| {
                PropertyReadAmbiguity::MissingContext(missing, property.context_param_names.clone())
            })?
            .into_iter()
            .map(|(argument, _)| argument)
            .collect::<Vec<_>>();
        property.ty = local.ty;
        property.context_count = local.context_params.len();
        apply_checked_accessor_shape(
            &mut property.getter,
            property.setter.as_deref_mut(),
            &local.context_params,
            local.ty,
        );
        Ok(Some(Box::new(ResolvedPropertyAccess {
            property,
            context_args,
        })))
    }

    fn type_body_local_property_ref(
        &self,
        receiver: Ty,
        property: &mut crate::symbol_resolver::ResolvedPropertyRef,
    ) {
        let Some(checked) = self.checked_body_local_property(receiver, &property.name) else {
            return;
        };
        if checked.stable_declaration != property.stable_declaration {
            return;
        }
        let Some(ty) = self.applied_checked_local_property_type(receiver, checked) else {
            return;
        };
        property.prop_ty = ty;
        property.context_count = checked.context_params.len();
        apply_checked_accessor_shape(
            &mut property.getter,
            property.setter.as_mut(),
            &checked.context_params,
            ty,
        );
    }

    /// The type a read of a checked body-local property produces: its declared type applied to
    /// the receiver's type arguments where it is declared on the receiver's own classifier.
    pub(super) fn checked_local_property_read_type(
        &self,
        receiver: Ty,
        checked: &CheckedLocalProperty,
    ) -> Ty {
        self.applied_checked_local_property_type(receiver, checked)
            .unwrap_or(checked.ty)
    }

    /// The declared type of a checked body-local property applied to the receiver's type
    /// arguments, as a member function of the classifier is. An inherited property would need the
    /// supertype's application; it keeps the unresolved projection (`None`).
    fn applied_checked_local_property_type(
        &self,
        receiver: Ty,
        checked: &CheckedLocalProperty,
    ) -> Option<Ty> {
        let declaring_receiver = crate::symbol_resolver::member_scope_receiver(receiver);
        if declaring_receiver.obj_internal() != Some(checked.owner) {
            return None;
        }
        let (bindings, _) = self.body_local_classifier_bindings(checked.owner, receiver)?;
        Some(crate::symbol_resolver::specialize_signature_output_type(
            &self.fed_source(),
            checked.ty,
            &bindings,
        ))
    }
}

/// The diagnostic for a checked body-local property the module provider does not publish. It is a
/// compiler invariant failure, reported as such rather than as a missing context value.
pub(super) fn unpublished_local_property_message(name: &str) -> String {
    format!("internal error: the local property '{name}' has no published declaration")
}

/// Give a provider's accessors of a body-local property the overlay's checked shape: its leading
/// context parameters, the getter's result, and the setter's value. The provider's projection of
/// a declaration whose header is still deferred may not know the context parameters yet; the
/// checked ones replace whatever leading prefix it published.
fn apply_checked_accessor_shape(
    getter: &mut crate::libraries::LibraryCallable,
    setter: Option<&mut crate::libraries::LibraryCallable>,
    context_params: &[Ty],
    ty: Ty,
) {
    let checked_contexts = |accessor: &mut crate::libraries::LibraryCallable| {
        let published = accessor.context_count.min(accessor.params.len());
        accessor.params.edit(|params| {
            params.splice(..published, context_params.iter().copied());
        });
        accessor.context_count = context_params.len();
    };
    checked_contexts(getter);
    getter.ret = ty;
    if let Some(setter) = setter {
        checked_contexts(setter);
        if let Some(value) = setter.params.last_mut() {
            *value = ty;
        }
    }
}
