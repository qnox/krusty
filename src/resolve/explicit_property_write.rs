//! Ordered selection and recording for a property write through an explicit receiver
//! (`receiver.name = value`) once no accessor-derived member was applicable.
//!
//! The families follow Kotlin's scope tower: a declared member property, a member setter, a
//! read-only member, a member extension from an implicit dispatch receiver, and only then a
//! top-level extension property. A family is queried only while every higher-priority family is
//! absent, and only the selected family records facts. A member property the site cannot see
//! yields all three member families when the read's tower selects an extension instead. In particular an extension's receiver
//! constraint on a postponed builder call belongs to the extension's selection: a shadowed
//! `B<String>.p` must not fix `T` when the member `B<T>.p` wins the write.

use super::constructor_property_writes::InitializedProperty;
use super::*;
use crate::types::TyKind;

/// The statement being checked and its already-typed value.
struct ExplicitWriteSite<'n> {
    stmt: StmtId,
    receiver: ExprId,
    /// The receiver's type as the write sees it (non-null after `?.`).
    receiver_ty: Ty,
    name: &'n str,
    value: ExprId,
    value_ty: Ty,
}

#[derive(Clone, Copy)]
struct SourcePropertyWrite {
    owner: TypeName,
    ty: Ty,
    is_var: bool,
    setter_visibility: Option<Visibility>,
    stable_declaration: Option<crate::fir::DeclarationId>,
}

enum ExplicitPropertyWrite {
    Source(SourcePropertyWrite),
    /// A member setter. A read-only declared property of the same name still supplies the value's
    /// expected type.
    Setter {
        setter: Box<crate::symbol_resolver::ResolvedPropertySetter>,
        declared_ty: Option<Ty>,
    },
    ReadOnlyMember(Ty),
    MemberExtension(Box<MemberExtensionProperty>),
    MemberExtensionAmbiguous,
    Extension(Box<crate::libraries::PropertyInfo>),
    ExtensionAmbiguous(Vec<crate::libraries::PropertyInfo>),
    None,
}

impl ExplicitPropertyWrite {
    fn expected_value_ty(&self) -> Option<Ty> {
        match self {
            Self::Source(property) => Some(property.ty),
            Self::Setter {
                setter,
                declared_ty,
            } => declared_ty.or_else(|| setter.callable.params.first().copied()),
            Self::ReadOnlyMember(ty) => Some(*ty),
            Self::MemberExtension(property) => Some(property.ty),
            Self::Extension(property) => Some(property.ty),
            Self::MemberExtensionAmbiguous | Self::ExtensionAmbiguous(_) | Self::None => None,
        }
    }
}

impl Checker<'_> {
    fn lookup_property_for_write(&self, receiver: Ty, name: &str) -> Option<SourcePropertyWrite> {
        if let Some(property) = self.checked_body_local_property_for_write(receiver, name) {
            return Some(SourcePropertyWrite {
                owner: property.owner,
                ty: property.ty,
                is_var: property.mutable,
                setter_visibility: property.mutable.then_some(property.visibility),
                stable_declaration: property.stable_declaration,
            });
        }
        let selected = self
            .resolver()
            .select_member_property_write_applicable_where(receiver.non_null(), name, |_| {
                Some((true, 0))
            })?;
        let property = selected.property?;
        Some(SourcePropertyWrite {
            owner: selected.owner,
            ty: selected.ty,
            is_var: property.setter.is_some(),
            setter_visibility: property.setter.as_ref().map(|_| property.setter_visibility),
            stable_declaration: property.stable_declaration,
        })
    }

    /// Select the write target of `receiver.name` on the non-accessor member rungs, in priority
    /// order. Nothing is recorded here.
    fn select_explicit_property_write(
        &self,
        scope: &CheckerScope<'_>,
        rt: Ty,
        name: &str,
    ) -> ExplicitPropertyWrite {
        // A member property the site cannot see yields its member rungs to the member extension
        // or extension property the read's tower selects.
        let member_rungs = !crate::assignable::can_be_null(self, rt)
            && !self.invisible_member_property_yields(scope, rt, name);
        let source_property = if member_rungs {
            rt.obj_internal()
                .and_then(|_| self.lookup_property_for_write(rt, name))
        } else {
            None
        };
        let setter = member_rungs
            .then(|| self.select_property_setter(rt, name))
            .flatten();
        if let Some(property) = source_property {
            if property.is_var || setter.is_none() {
                return ExplicitPropertyWrite::Source(property);
            }
        }
        if let Some(setter) = setter {
            return ExplicitPropertyWrite::Setter {
                setter: Box::new(setter),
                declared_ty: source_property.map(|property| property.ty),
            };
        }
        if let Some(property) = member_rungs
            .then(|| self.resolver().select_member_property(rt, name))
            .flatten()
            .and_then(|selected| selected.property)
            .filter(|property| property.setter.is_none())
        {
            return ExplicitPropertyWrite::ReadOnlyMember(property.ty);
        }
        match self.member_extension_property_for_write(scope, rt, name) {
            Ok(Some(property)) => {
                return ExplicitPropertyWrite::MemberExtension(Box::new(property))
            }
            Err(()) => return ExplicitPropertyWrite::MemberExtensionAmbiguous,
            Ok(None) => {}
        }
        let type_variables = self.postponed_type_variables_in(rt);
        let resolver = self.resolver().with_type_variables(&type_variables);
        match resolver.select_extension_property_for_write(rt, name) {
            Ok(Some(property)) => ExplicitPropertyWrite::Extension(Box::new(property)),
            Ok(None) => ExplicitPropertyWrite::None,
            Err(crate::symbol_resolver::AmbiguousExtensionProperty(candidates)) => {
                ExplicitPropertyWrite::ExtensionAmbiguous(candidates)
            }
        }
    }

    /// The type of the `val` this write names, which only an overloaded assignment may take.
    /// A constructor initializing its own `val` is not such a write.
    fn read_only_target_type(
        &mut self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        name: &str,
        selection: &ExplicitPropertyWrite,
    ) -> Option<Ty> {
        match selection {
            ExplicitPropertyWrite::Source(property) => (!property.is_var
                && self
                    .deferred_constructor_receiver(scope, receiver, name, property.owner)
                    .is_none())
            .then_some(property.ty),
            ExplicitPropertyWrite::ReadOnlyMember(ty) => Some(*ty),
            ExplicitPropertyWrite::MemberExtension(property) => {
                (!property.is_var).then_some(property.ty)
            }
            ExplicitPropertyWrite::Extension(property) => {
                property.setter.is_none().then_some(property.ty)
            }
            ExplicitPropertyWrite::Setter { .. }
            | ExplicitPropertyWrite::MemberExtensionAmbiguous
            | ExplicitPropertyWrite::ExtensionAmbiguous(_)
            | ExplicitPropertyWrite::None => None,
        }
    }

    /// Check and record `receiver.name = value` through the selected non-accessor member rung.
    pub(super) fn assign_explicit_receiver_property(
        &mut self,
        scope: &CheckerScope<'_>,
        s: StmtId,
        receiver: ExprId,
        name: &str,
        value: ExprId,
        rt: Ty,
    ) {
        let selection = self.select_explicit_property_write(scope, rt, name);
        crate::trace_compiler!(
            "resolve",
            "member assignment name={name} receiver={rt:?} selected={}",
            match &selection {
                ExplicitPropertyWrite::Source(_) => "source",
                ExplicitPropertyWrite::Setter { .. } => "member setter",
                ExplicitPropertyWrite::ReadOnlyMember(_) => "read-only member",
                ExplicitPropertyWrite::MemberExtension(_) => "member extension",
                ExplicitPropertyWrite::MemberExtensionAmbiguous => "ambiguous member extension",
                ExplicitPropertyWrite::Extension(_) => "extension",
                ExplicitPropertyWrite::ExtensionAmbiguous(_) => "ambiguous extension",
                ExplicitPropertyWrite::None => "none",
            },
        );
        if let Some(target_ty) = self.read_only_target_type(scope, receiver, name, &selection) {
            if self.try_overloaded_assignment(scope, s, target_ty, value) {
                return;
            }
        }
        let vt = match selection.expected_value_ty() {
            Some(expected) => {
                let nominal = self.expr_expected(scope, value, expected);
                self.recorded_expression_type_for_expected(scope, value, nominal, expected)
            }
            None => self.expr(scope, value),
        };
        let span = self.file.stmt_spans[s.0 as usize];
        let target_span = self.assignment_target_span(s);
        let site = ExplicitWriteSite {
            stmt: s,
            receiver,
            receiver_ty: rt,
            name,
            value,
            value_ty: vt,
        };
        match selection {
            ExplicitPropertyWrite::Source(property) => {
                self.write_source_property(scope, &site, property);
            }
            ExplicitPropertyWrite::Setter { setter, .. } => {
                let setter_declaration = setter.stable_declaration;
                let callable = setter.callable;
                let pty = callable.params.first().copied().unwrap_or(Ty::Error);
                self.resolver().offer_var_assignment(pty);
                self.expect_assignable(
                    pty,
                    vt,
                    self.value_diagnostic_span(value, vt),
                    "assignment",
                );
                let owner = callable.owner;
                if setter.visibility != Visibility::Public {
                    self.reject_callable_if_inaccessible(
                        setter.visibility,
                        name,
                        owner,
                        callable.external_identity,
                        target_span,
                    );
                }
                self.stmt_lowers.insert(
                    s,
                    StmtLowering::MemberPropertyWrite {
                        stable_declaration: setter_declaration,
                        backing_field: false,
                        setter: Some(Box::new(callable)),
                        setter_declaration,
                        owner,
                        name: name.to_string(),
                        ty: pty,
                        interface: self.resolved_owner_is_interface(owner),
                        context_access: None,
                    },
                );
            }
            ExplicitPropertyWrite::ReadOnlyMember(_) => {
                self.report_val_reassignment(target_span);
            }
            ExplicitPropertyWrite::MemberExtension(property) => {
                self.write_member_extension_property(scope, &site, *property);
            }
            ExplicitPropertyWrite::MemberExtensionAmbiguous => {
                self.diags.error(
                    span,
                    format!("overload resolution ambiguity for member '{name}'"),
                );
            }
            ExplicitPropertyWrite::Extension(property) => {
                self.write_extension_property(scope, &site, *property);
            }
            ExplicitPropertyWrite::ExtensionAmbiguous(candidates) => self.diags.report_error(
                self.assignment_member_name_span(s, name),
                Self::ambiguous_properties_message(&candidates),
            ),
            ExplicitPropertyWrite::None
                if crate::assignable::can_be_null(self, rt)
                    && !matches!(
                        self.select_explicit_property_write(scope, rt.definitely_non_null(), name),
                        ExplicitPropertyWrite::None
                    ) =>
            {
                self.report_nullable_receiver(self.assignment_member_dot_span(s), rt);
            }
            ExplicitPropertyWrite::None
                if matches!(rt.kind(), TyKind::Obj(..))
                    || super::diagnostic_selection::receiver_type_parameter(rt).is_some() =>
            {
                let hidden_deprecated = self
                    .resolver()
                    .receiver_has_hidden_deprecated_property_accessor(
                        rt,
                        name,
                        crate::symbol_resolver::PropertyAccess::Write,
                    );
                let report = self.unresolved_member_on_type(scope, name, rt, hidden_deprecated);
                self.diags
                    .report_error(self.assignment_member_name_span(s, name), report);
            }
            ExplicitPropertyWrite::None if rt == Ty::Error => {}
            ExplicitPropertyWrite::None => self.diags.error(
                span,
                format!("cannot assign to a member of '{}'", rt.source_name()),
            ),
        }
    }

    fn write_source_property(
        &mut self,
        scope: &CheckerScope<'_>,
        site: &ExplicitWriteSite<'_>,
        property: SourcePropertyWrite,
    ) {
        let SourcePropertyWrite {
            owner,
            ty,
            is_var,
            setter_visibility,
            stable_declaration,
        } = property;
        let target_span = self.assignment_target_span(site.stmt);
        // A deferred `val` has no setter, but each constructor may initialize its backing field.
        // Constructor scopes publish that one permission on the existing dispatch-property
        // binding. Explicit `this.p = …` must consume the same binding as bare `p = …`; looking
        // only at the class declaration here incorrectly turns the initialization into a
        // reassignment.
        let initialized_through = (!is_var)
            .then(|| self.deferred_constructor_receiver(scope, site.receiver, site.name, owner))
            .flatten();
        let deferred_constructor_write = initialized_through.is_some();
        if is_var {
            self.resolver().offer_var_assignment(ty);
        }
        if !is_var && !deferred_constructor_write {
            self.report_val_reassignment(target_span);
        } else if let Some(visibility) = setter_visibility {
            if visibility != Visibility::Public {
                self.reject_if_inaccessible(visibility, site.name, owner, target_span);
            }
        }
        self.expect_assignable(
            ty,
            site.value_ty,
            self.value_diagnostic_span(site.value, site.value_ty),
            "assignment",
        );
        if let Some(receiver_identity) = initialized_through {
            let initialized = InitializedProperty {
                receiver_identity,
                owner,
                name: site.name,
                ty,
            };
            self.record_initialized_property(scope, initialized, site.value, site.value_ty);
        }
        if is_var || deferred_constructor_write {
            // A body-local property with context parameters takes the values this site selects
            // for them, exactly as its read does.
            let local = self
                .checked_body_local_property_for_write(site.receiver_ty, site.name)
                .filter(|local| local.stable_declaration == stable_declaration)
                .cloned();
            let context_access = match local.map(|local| {
                self.body_local_property_context_access(scope, site.receiver_ty, site.name, &local)
            }) {
                None => None,
                Some(Ok(access)) => access,
                Some(Err(PropertyReadAmbiguity::UnpublishedLocalProperty)) => {
                    self.diags.error(
                        target_span,
                        body_local_property_selection::unpublished_local_property_message(
                            site.name,
                        ),
                    );
                    return;
                }
                Some(Err(_)) => {
                    self.no_context_argument(target_span, site.name);
                    return;
                }
            };
            let lowering = StmtLowering::MemberPropertyWrite {
                stable_declaration,
                backing_field: deferred_constructor_write,
                setter: None,
                setter_declaration: None,
                owner,
                name: site.name.to_string(),
                ty,
                interface: self.resolved_owner_is_interface(owner),
                context_access,
            };
            self.stmt_lowers.insert(site.stmt, lowering);
        }
    }

    fn write_member_extension_property(
        &mut self,
        scope: &CheckerScope<'_>,
        site: &ExplicitWriteSite<'_>,
        property: MemberExtensionProperty,
    ) {
        let target_span = self.assignment_target_span(site.stmt);
        // A write is governed by the setter, not merely by the visibility of the readable
        // property. Resolve that semantic fact here for every implicit-dispatch origin; lowering
        // receives only an already-authorized accessor plan.
        let write_visibility = property.setter_visibility.unwrap_or(property.visibility);
        if write_visibility != Visibility::Public {
            self.reject_callable_if_inaccessible(
                write_visibility,
                site.name,
                property.owner,
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.external_identity)
                    .or_else(|| {
                        property
                            .getter
                            .as_ref()
                            .and_then(|getter| getter.external_identity)
                    }),
                target_span,
            );
        }
        self.mark_extension_receiver_stmt_used(site.stmt, property.dispatch_receiver);
        for source in &property.context_args {
            let ResolvedContextArgument::ImplicitReceiver(selected) = source else {
                continue;
            };
            if let Some(receiver) = self
                .implicit_receivers(scope)
                .into_iter()
                .find(|receiver| receiver.ty == selected.ty && receiver.current == selected.current)
            {
                self.mark_extension_receiver_stmt_used(site.stmt, receiver);
            }
        }
        self.admit_assignment(target_span, property.ty, property.is_var);
        self.expect_assignable(
            property.ty,
            site.value_ty,
            self.value_diagnostic_span(site.value, site.value_ty),
            "assignment",
        );
        let type_arguments = self.selected_member_extension_type_arguments(&property);
        self.stmt_lowers.insert(
            site.stmt,
            StmtLowering::MemberExtensionPropertyWrite {
                type_arguments,
                stable_declaration: property.stable_declaration,
                setter: property.setter.map(Box::new),
                dispatch_receiver: self.implicit_receiver_selection(property.dispatch_receiver),
                owner: property.owner,
                receiver: property.declared_receiver,
                ty: property.ty,
                context_params: property.context_params,
                context_args: property.context_args,
            },
        );
    }

    /// Record the selected top-level extension-property write. Only here, once the extension has
    /// won the write, does a receiver over a postponed call's type variables add its constraint
    /// against the declared receiver to that call.
    fn write_extension_property(
        &mut self,
        scope: &CheckerScope<'_>,
        site: &ExplicitWriteSite<'_>,
        property: crate::libraries::PropertyInfo,
    ) {
        let target_span = self.assignment_target_span(site.stmt);
        if let Some(declared) = property.receiver {
            if self.postponed_call_mentions(site.receiver_ty) {
                let span = self.span(site.receiver);
                self.expect_assignable(declared, site.receiver_ty, span, "extension receiver");
            }
        }
        self.admit_assignment(target_span, property.ty, property.setter.is_some());
        self.expect_assignable(
            property.ty,
            site.value_ty,
            self.value_diagnostic_span(site.value, site.value_ty),
            "assignment",
        );
        let context_args = if property.context_count == 0 {
            Vec::new()
        } else {
            let Some(context_args) = property
                .getter
                .params
                .get(..property.context_count)
                .and_then(|context_types| self.select_context_arguments(scope, context_types))
            else {
                self.no_context_argument(target_span, site.name);
                return;
            };
            context_args
        };
        self.stmt_lowers.insert(
            site.stmt,
            StmtLowering::ExtensionPropertyWrite {
                access: Box::new(ResolvedPropertyAccess {
                    property,
                    context_args,
                }),
            },
        );
    }

    pub(super) fn assign_accessor_member_property(
        &mut self,
        scope: &CheckerScope<'_>,
        site: AccessorMemberWriteSite,
        property: crate::libraries::PropertyInfo,
    ) {
        let AccessorMemberWriteSite {
            stmt,
            receiver,
            receiver_ty,
            dispatch_receiver_ty,
            safe,
            name,
            value,
            owner,
            interface,
        } = site;
        let target_span = self.assignment_target_span(stmt);
        let initialized_through = property
            .setter
            .is_none()
            .then(|| self.deferred_constructor_receiver(scope, receiver, &name, owner))
            .flatten();
        let deferred_constructor_write = initialized_through.is_some();
        if property.setter.is_none() && !deferred_constructor_write {
            if !self.try_overloaded_assignment(scope, stmt, property.ty, value) {
                self.report_val_reassignment(target_span);
            }
            return;
        }
        if property.setter.is_some() {
            self.resolver().offer_var_assignment(property.ty);
        }
        let context_args = if deferred_constructor_write || property.context_count == 0 {
            Vec::new()
        } else {
            let setter = property
                .setter
                .as_ref()
                .expect("a non-deferred writable property has a setter");
            let Some(context_types) = setter.params.get(..property.context_count) else {
                self.no_context_argument(target_span, name);
                return;
            };
            let Some(context_args) = self.select_context_arguments(scope, context_types) else {
                self.no_context_argument(target_span, name);
                return;
            };
            context_args
        };
        if property.setter_visibility != Visibility::Public
            && !self.receiver_callable_accessible(
                property.setter_visibility,
                owner,
                dispatch_receiver_ty,
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.external_identity),
            )
        {
            self.report_inaccessible_property(
                property.setter_visibility,
                &name,
                property.ty,
                owner,
                property.getter.external_property_identity,
                target_span,
            );
        } else if !deferred_constructor_write {
            self.report_companion_protected_subclass_use(
                property.setter_visibility,
                owner,
                property.stable_declaration,
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.external_identity),
                property.is_const,
                target_span,
            );
        }
        let value_ty = self.safe_member_assignment_value(
            scope,
            safe,
            receiver,
            receiver_ty,
            value,
            Some(property.ty),
        );
        let value_ty =
            self.recorded_expression_type_for_expected(scope, value, value_ty, property.ty);
        self.expect_assignable(
            property.ty,
            value_ty,
            self.value_diagnostic_span(value, value_ty),
            "assignment",
        );
        if let Some(receiver_identity) = initialized_through {
            let initialized = InitializedProperty {
                receiver_identity,
                owner,
                name: &name,
                ty: property.ty,
            };
            self.record_initialized_property(scope, initialized, value, value_ty);
        }
        self.stmt_lowers.insert(
            stmt,
            StmtLowering::MemberPropertyWrite {
                stable_declaration: property.stable_declaration,
                backing_field: deferred_constructor_write,
                setter: property.setter.clone(),
                setter_declaration: property.setter_declaration.or(property.stable_declaration),
                owner,
                name,
                ty: property.ty,
                interface,
                context_access: (!deferred_constructor_write).then(|| {
                    Box::new(ResolvedPropertyAccess {
                        property,
                        context_args,
                    })
                }),
            },
        );
    }
}

pub(super) struct AccessorMemberWriteSite {
    pub(super) stmt: StmtId,
    pub(super) receiver: ExprId,
    pub(super) receiver_ty: Ty,
    pub(super) dispatch_receiver_ty: Ty,
    pub(super) safe: bool,
    pub(super) name: String,
    pub(super) value: ExprId,
    pub(super) owner: TypeName,
    pub(super) interface: bool,
}
