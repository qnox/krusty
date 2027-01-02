//! Ordered selection and recording for writes through implicit receiver and static-scope rungs.

use super::member_extension_properties::MemberExtensionProperty;
use super::*;

/// A bare property write selected through Kotlin's ordered implicit-receiver tower.
///
/// The receiver identity and declaration are one semantic result. Keeping them together prevents
/// lowering from searching the physical scope by type or re-running member/extension selection.
#[derive(Clone, Debug)]
pub enum ImplicitPropertyWriteTarget {
    Member {
        receiver: ImplicitReceiverSelection,
        stable_declaration: Option<crate::fir::DeclarationId>,
        property_ty: Ty,
        context_args: Vec<ResolvedContextArgument>,
        getter: Option<Box<crate::symbol_resolver::ResolvedMember>>,
        setter: Option<Box<crate::symbol_resolver::ResolvedPropertySetter>>,
    },
    Extension {
        receiver: ImplicitReceiverSelection,
        access: Box<ResolvedPropertyAccess>,
    },
    /// A `var` member extension of an implicit dispatch receiver, read and written on an implicit
    /// extension receiver.
    MemberExtension {
        receiver: ImplicitReceiverSelection,
        property: Box<ImplicitMemberExtensionWrite>,
    },
}

/// The selected facts of a member-extension property written without a receiver expression.
#[derive(Clone, Debug)]
pub struct ImplicitMemberExtensionWrite {
    pub(crate) dispatch_receiver: ImplicitReceiverSelection,
    pub(crate) stable_declaration: Option<crate::fir::DeclarationId>,
    pub(crate) getter: Option<Box<crate::libraries::LibraryCallable>>,
    pub(crate) setter: Option<Box<crate::libraries::LibraryCallable>>,
    pub(crate) ty: Ty,
    pub(crate) context_args: Vec<ResolvedContextArgument>,
    pub(crate) type_arguments: Option<Box<SelectedGenericCall>>,
}

/// Why one receiver rung selects no single property to write.
enum ReceiverWriteAmbiguity {
    Accessors(Vec<String>),
    MemberExtensions,
}

pub(super) struct ImplicitPropertyWriteResolution {
    pub(super) receiver: ImplicitReceiver,
    pub(super) property_ty: Ty,
    pub(super) is_var: bool,
    context_args: Vec<ResolvedContextArgument>,
    pub(super) getter: Option<crate::symbol_resolver::ResolvedMember>,
    pub(super) setter: Option<crate::symbol_resolver::ResolvedPropertySetter>,
    extension: Option<ResolvedPropertyAccess>,
    stable_declaration: Option<crate::fir::DeclarationId>,
    pub(super) shadowing_kotlin_property: Option<crate::symbol_resolver::ShadowingKotlinProperty>,
    /// The member extension this write selected, under the name it was written with.
    member_extension: Option<(String, Box<MemberExtensionProperty>)>,
}

pub(super) enum PropertyWriteSelection {
    None,
    Implicit(Box<ImplicitPropertyWriteResolution>),
    Receiverless(Box<ResolvedPropertyAccess>),
    /// A language-defined classifier property selected by the same implicit tower as reads. These
    /// properties are read-only, but still terminate write lookup so a farther mutable property
    /// cannot become a fallback target.
    ClassifierProperty(Box<crate::libraries::ClassifierProperty>),
    MissingContext(MissingContextParameters, Vec<String>),
    AccessorAmbiguous(Vec<String>),
    Ambiguous,
}

impl PropertyWriteSelection {
    pub(super) fn storage(&self) -> Option<(Ty, bool)> {
        match self {
            Self::Implicit(property) => Some((property.property_ty, property.is_var)),
            Self::Receiverless(property) => {
                Some((property.property.ty, property.property.setter.is_some()))
            }
            Self::ClassifierProperty(property) => Some((property.ty, false)),
            Self::None
            | Self::MissingContext(..)
            | Self::AccessorAmbiguous(_)
            | Self::Ambiguous => None,
        }
    }
}

impl From<ReceiverWriteAmbiguity> for PropertyWriteSelection {
    fn from(ambiguity: ReceiverWriteAmbiguity) -> Self {
        match ambiguity {
            ReceiverWriteAmbiguity::Accessors(candidates) => Self::AccessorAmbiguous(candidates),
            ReceiverWriteAmbiguity::MemberExtensions => Self::Ambiguous,
        }
    }
}

impl Checker<'_> {
    fn select_declared_top_level_property_for_write(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> TopLevelPropertySelection {
        let properties = self.resolver().top_level_properties_for_write(name);
        self.select_top_level_property_candidates_for_access(
            scope,
            properties,
            crate::symbol_resolver::PropertyAccess::Write,
        )
    }

    /// Resolve a bare property write through Kotlin's ordered implicit rungs. A read-only property
    /// on a nearer rung is terminal and must not fall through to a farther writable property.
    pub(super) fn implicit_property_write(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> PropertyWriteSelection {
        for rung in self.implicit_rungs(scope) {
            match rung {
                implicit_rungs::ImplicitRung::PrioritizedClassifierProperties(owner) => {
                    if let Some((_, property)) = self.classifier_property_for_owner(owner, name) {
                        return PropertyWriteSelection::ClassifierProperty(Box::new(property));
                    }
                }
                implicit_rungs::ImplicitRung::Receiver(receiver) => {
                    match self.property_write_on_receiver(scope, receiver, name) {
                        Ok(Some(property)) => {
                            return PropertyWriteSelection::Implicit(Box::new(property));
                        }
                        Ok(None) => {}
                        Err(ambiguity) => return ambiguity.into(),
                    }
                }
                implicit_rungs::ImplicitRung::StaticScope(classifier) => {
                    match self.select_static_scope_property_for_write(scope, classifier, name) {
                        TopLevelPropertySelection::None => {}
                        TopLevelPropertySelection::Selected(property) => {
                            return PropertyWriteSelection::Receiverless(property);
                        }
                        TopLevelPropertySelection::MissingContext(missing, names) => {
                            return PropertyWriteSelection::MissingContext(missing, names);
                        }
                        TopLevelPropertySelection::Ambiguous => {
                            return PropertyWriteSelection::Ambiguous;
                        }
                    }
                }
            }
        }
        if let Some((receiver, declared_name, _)) = self.imported_singleton_member(name) {
            match self.property_write_on_receiver(scope, receiver, &declared_name) {
                Ok(Some(property)) => {
                    return PropertyWriteSelection::Implicit(Box::new(property));
                }
                Ok(None) => {}
                Err(ambiguity) => return ambiguity.into(),
            }
        }
        match self.select_declared_top_level_property_for_write(scope, name) {
            TopLevelPropertySelection::None => PropertyWriteSelection::None,
            TopLevelPropertySelection::Selected(property) => {
                PropertyWriteSelection::Receiverless(property)
            }
            TopLevelPropertySelection::MissingContext(missing, names) => {
                PropertyWriteSelection::MissingContext(missing, names)
            }
            TopLevelPropertySelection::Ambiguous => PropertyWriteSelection::Ambiguous,
        }
    }

    fn property_write_on_receiver(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ImplicitReceiver,
        name: &str,
    ) -> Result<Option<ImplicitPropertyWriteResolution>, ReceiverWriteAmbiguity> {
        // A smart cast that adds no property of this name writes through the declared receiver.
        let receiver = self
            .unnarrowed_property_receiver(receiver.declared_ty, receiver.ty, name, true)
            .map_or(receiver, |declared| ImplicitReceiver {
                ty: declared,
                ..receiver
            });
        if let Some(property) = self.checked_body_local_property_for_write(receiver.ty, name) {
            // A scope without a value for one of its context parameters cannot write it through
            // this receiver, as for a provider property.
            let Ok(access) =
                self.body_local_property_context_access(scope, receiver.ty, name, property)
            else {
                return Ok(None);
            };
            return Ok(Some(ImplicitPropertyWriteResolution {
                receiver,
                property_ty: property.ty,
                is_var: property.mutable,
                context_args: access.map_or_else(Vec::new, |access| access.context_args),
                getter: None,
                setter: None,
                extension: None,
                stable_declaration: property.stable_declaration,
                shadowing_kotlin_property: None,
                member_extension: None,
            }));
        }
        let selected = self
            .resolver()
            .select_member_property_write_applicable_where(receiver.ty, name, |property| {
                let context_types = property.getter.params.get(..property.context_count)?;
                self.select_context_arguments_with_types(scope, context_types)
                    .ok()
                    .map(|_| {
                        (
                            self.receiver_callable_accessible(
                                property.visibility,
                                property.owner,
                                receiver.ty,
                                property.getter.external_identity,
                            ),
                            property.context_count,
                        )
                    })
            });
        if let Some(selected) = selected {
            if let Some(candidates) = self.competing_accessor_candidates(name, &selected) {
                return Err(ReceiverWriteAmbiguity::Accessors(candidates));
            }
            let selected_ty = selected.ty;
            let shadowing_kotlin_property = selected.shadowing_kotlin_property;
            let Some(property) = selected.property else {
                return Ok(None);
            };
            let Some(context_types) = property.getter.params.get(..property.context_count) else {
                return Ok(None);
            };
            let Some(context_args) = self.select_context_arguments(scope, context_types) else {
                return Ok(None);
            };
            let mut getter = crate::symbol_resolver::ResolvedMember::from_callable(
                receiver.ty,
                property.getter.clone(),
                false,
            );
            getter.context_args = context_args.iter().cloned().map(Some).collect();
            getter.member.context_count = property.context_count;
            getter.member.stable_declaration =
                property.getter_declaration.or(property.stable_declaration);
            let setter = property.setter.clone().map(|callable| {
                crate::symbol_resolver::ResolvedPropertySetter {
                    callable: *callable,
                    visibility: property.setter_visibility,
                    source_member: property.source_member,
                    stable_declaration: property.stable_declaration,
                }
            });
            return Ok(Some(ImplicitPropertyWriteResolution {
                receiver,
                property_ty: selected_ty,
                is_var: setter.is_some(),
                context_args,
                getter: Some(getter),
                setter,
                extension: None,
                stable_declaration: property.stable_declaration,
                shadowing_kotlin_property,
                member_extension: None,
            }));
        }
        // A member extension of an implicit dispatch receiver is a level above top-level
        // extensions, as for an explicit receiver.
        match self.member_extension_property_for_write(scope, receiver.ty, name) {
            Ok(Some(property)) => {
                return Ok(Some(ImplicitPropertyWriteResolution {
                    receiver,
                    property_ty: property.ty,
                    is_var: property.is_var,
                    context_args: property.context_args.clone(),
                    getter: None,
                    setter: None,
                    extension: None,
                    stable_declaration: property.stable_declaration,
                    shadowing_kotlin_property: None,
                    member_extension: Some((name.to_string(), Box::new(property))),
                }));
            }
            Ok(None) => {}
            Err(()) => return Err(ReceiverWriteAmbiguity::MemberExtensions),
        }
        let type_variables = self.postponed_type_variables_in(receiver.ty);
        let resolver = self.resolver().with_type_variables(&type_variables);
        if let Ok(Some(property)) = resolver.select_extension_property_for_write(receiver.ty, name)
        {
            let context_args = if property.context_count == 0 {
                Vec::new()
            } else {
                let Some(context_types) = property.getter.params.get(..property.context_count)
                else {
                    return Ok(None);
                };
                let Some(context_args) = self.select_context_arguments(scope, context_types) else {
                    return Ok(None);
                };
                context_args
            };
            return Ok(Some(ImplicitPropertyWriteResolution {
                receiver,
                property_ty: property.ty,
                is_var: property.setter.is_some(),
                context_args: Vec::new(),
                getter: None,
                setter: None,
                extension: Some(ResolvedPropertyAccess {
                    property,
                    context_args,
                }),
                stable_declaration: None,
                shadowing_kotlin_property: None,
                member_extension: None,
            }));
        }
        Ok(None)
    }

    fn implicit_property_write_target(
        &self,
        resolution: &ImplicitPropertyWriteResolution,
    ) -> ImplicitPropertyWriteTarget {
        let receiver = self.implicit_write_receiver_selection(resolution.receiver);
        if let Some((_, property)) = &resolution.member_extension {
            ImplicitPropertyWriteTarget::MemberExtension {
                receiver,
                property: Box::new(ImplicitMemberExtensionWrite {
                    dispatch_receiver: self.implicit_receiver_selection(property.dispatch_receiver),
                    stable_declaration: property.stable_declaration,
                    getter: property.getter.clone().map(Box::new),
                    setter: property.setter.clone().map(Box::new),
                    ty: property.ty,
                    context_args: property.context_args.clone(),
                    type_arguments: self.selected_member_extension_type_arguments(property),
                }),
            }
        } else if let Some(access) = &resolution.extension {
            ImplicitPropertyWriteTarget::Extension {
                receiver,
                access: Box::new(access.clone()),
            }
        } else {
            // The target names the property once: its own declaration, or the one its getter was
            // selected from when the write resolution carries none.
            let stable_declaration = resolution.stable_declaration.or_else(|| {
                resolution
                    .getter
                    .as_ref()
                    .and_then(|getter| getter.member.stable_declaration)
            });
            ImplicitPropertyWriteTarget::Member {
                receiver,
                stable_declaration,
                property_ty: resolution.property_ty,
                context_args: resolution.context_args.clone(),
                getter: resolution.getter.clone().map(Box::new),
                setter: resolution.setter.clone().map(Box::new),
            }
        }
    }

    /// An implicit receiver over a postponed call's type variables adds its constraint against
    /// the selected extension property's declared receiver to that call.
    fn constrain_postponed_extension_receiver(
        &mut self,
        resolution: &ImplicitPropertyWriteResolution,
        span: Span,
    ) {
        let declared = resolution
            .extension
            .as_ref()
            .and_then(|access| access.property.receiver);
        if let Some(declared) = declared {
            self.constrain_postponed_receiver(declared, resolution.receiver.ty, span);
        }
    }

    /// A write through an implicit receiver to a protected companion property of a superclass.
    pub(super) fn report_companion_protected_property_write(
        &mut self,
        resolution: &ImplicitPropertyWriteResolution,
        span: Span,
    ) {
        let Some(setter) = resolution.setter.as_ref() else {
            return;
        };
        self.report_companion_protected_subclass_use(
            setter.visibility,
            setter.callable.owner,
            resolution.stable_declaration,
            setter.callable.external_identity,
            false,
            span,
        );
    }

    pub(super) fn record_implicit_property_write(
        &mut self,
        scope: &CheckerScope<'_>,
        stmt: StmtId,
        selection: &PropertyWriteSelection,
    ) {
        match selection {
            PropertyWriteSelection::Implicit(resolution) => {
                let span = self.file.stmt_spans[stmt.0 as usize];
                self.constrain_postponed_extension_receiver(resolution, span);
                if let Some((name, property)) = &resolution.member_extension {
                    self.constrain_postponed_receiver(
                        property.declared_receiver,
                        resolution.receiver.ty,
                        span,
                    );
                    self.check_member_extension_setter_access(
                        name,
                        property,
                        self.assignment_target_span(stmt),
                    );
                    self.mark_extension_receiver_stmt_used(stmt, property.dispatch_receiver);
                    for receiver in self.context_implicit_receivers(scope, &property.context_args) {
                        self.mark_extension_receiver_stmt_used(stmt, receiver);
                    }
                }
                let target = self.implicit_property_write_target(resolution);
                self.stmt_lowers
                    .insert(stmt, StmtLowering::ImplicitPropertyWrite(Box::new(target)));
            }
            PropertyWriteSelection::Receiverless(property) => {
                self.stmt_lowers
                    .insert(stmt, StmtLowering::TopLevelPropertySet(property.clone()));
            }
            PropertyWriteSelection::None
            | PropertyWriteSelection::ClassifierProperty(_)
            | PropertyWriteSelection::MissingContext(..)
            | PropertyWriteSelection::AccessorAmbiguous(_)
            | PropertyWriteSelection::Ambiguous => {}
        }
    }

    pub(super) fn record_implicit_property_incdec(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        selection: &PropertyWriteSelection,
    ) {
        match selection {
            PropertyWriteSelection::Implicit(resolution) => {
                self.mark_extension_receiver_used(expression, resolution.receiver);
                self.constrain_postponed_extension_receiver(resolution, self.span(expression));
                if let Some((name, property)) = &resolution.member_extension {
                    self.constrain_postponed_receiver(
                        property.declared_receiver,
                        resolution.receiver.ty,
                        self.span(expression),
                    );
                    self.check_member_extension_setter_access(
                        name,
                        property,
                        self.span(expression),
                    );
                    self.mark_extension_receiver_used(expression, property.dispatch_receiver);
                    self.mark_context_extension_receiver_used(
                        scope,
                        expression,
                        &property.context_args,
                    );
                }
                let target = self.implicit_property_write_target(resolution);
                self.expr_lowers.insert(
                    expression,
                    ExprLowering::ImplicitPropertyIncDec(Box::new(target)),
                );
            }
            PropertyWriteSelection::Receiverless(property) => {
                self.expr_lowers.insert(
                    expression,
                    ExprLowering::TopLevelPropertyIncDec(property.clone()),
                );
            }
            PropertyWriteSelection::None
            | PropertyWriteSelection::ClassifierProperty(_)
            | PropertyWriteSelection::MissingContext(..)
            | PropertyWriteSelection::AccessorAmbiguous(_)
            | PropertyWriteSelection::Ambiguous => {}
        }
    }
}
