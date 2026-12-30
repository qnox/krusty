//! The abstract members an enum entry leaves unimplemented.
//!
//! An entry is an instance of the enum or of an anonymous subclass written as its body, so it owes
//! every abstract member the enum declares or inherits and does not implement. An entry discharges an
//! obligation either via an override edge frozen in Pass 1 or by declaring a concrete member in its
//! own body whose input slot matches the specialized obligation.

use super::super::abstract_obligations::{
    implements_abstract_function, implements_abstract_property, UnimplementedDeclaration,
};
use super::super::override_plans::{function_target, property_accessor_target};
use super::super::{
    declaration_rendering, semantic_value_parameter_ty, type_name_nested_child, Checker,
    CheckerScope, ScopeKind,
};
use crate::ast::{ClassDecl, FunDecl, PropDecl};
use crate::fir::DeclarationKind;
use crate::libraries::{
    FnKind, FunctionInfo, GenericSig, LibraryCallable, PropKind, PropertyAccessorAvailability,
    PropertyInfo, PropertyProducer, PropertyReadStability,
};
use crate::types::{Ty, TyParamName, TypeName, Visibility};

impl Checker<'_> {
    /// Report, per entry of the enum, the abstract members its body does not implement.
    pub(in crate::resolve) fn report_enum_entries_missing_members(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &ClassDecl,
        current_owner: Option<TypeName>,
    ) {
        if self.discover_anonymous_captures || self.signature_defaults_only {
            return;
        }
        let Some(owner) = current_owner else {
            return;
        };
        let obligations = self
            .unimplemented_abstract_members(owner)
            .into_iter()
            .filter(|member| !member.is_invisible_from(owner))
            .collect::<Vec<_>>();
        if obligations.is_empty() {
            return;
        }
        let entry_declarations = class
            .enum_entries
            .iter()
            .map(|entry| {
                let entry_owner = type_name_nested_child(owner, &entry.name);
                let methods = entry
                    .methods
                    .iter()
                    .map(|method| self.enum_entry_method_info(scope, entry_owner, method))
                    .collect::<Vec<_>>();
                let properties = entry
                    .props
                    .iter()
                    .map(|property| self.enum_entry_property_info(scope, entry_owner, property))
                    .collect::<Vec<_>>();
                (methods, properties)
            })
            .collect::<Vec<_>>();

        let source = self.fed_source();
        let hierarchy_classifiers =
            crate::symbol_resolver::applied_hierarchy(&source, Ty::obj_name(owner))
                .into_iter()
                .map(|(classifier, _, _)| classifier)
                .collect::<Vec<_>>();
        let enum_declaration = self
            .resolved_index
            .and_then(|index| index.classifier_declaration(owner));
        let mut reports = Vec::new();
        for (entry, (entry_methods, entry_properties)) in
            class.enum_entries.iter().zip(&entry_declarations)
        {
            let entry_declaration =
                self.resolved_index
                    .zip(enum_declaration)
                    .and_then(|(index, enum_declaration)| {
                        index
                            .owned_declarations(enum_declaration)
                            .iter()
                            .copied()
                            .find(|&member| {
                                index
                                    .declaration_header(member)
                                    .is_some_and(|header| header.kind == DeclarationKind::EnumEntry)
                                    && index.declaration_name(member) == Some(entry.name.as_str())
                            })
                    });
            let functions = self
                .resolved_index
                .zip(entry_declaration)
                .map(|(index, entry_declaration)| index.function_overrides(entry_declaration))
                .unwrap_or_default();
            let properties = self
                .resolved_index
                .zip(entry_declaration)
                .map(|(index, entry_declaration)| index.property_overrides(entry_declaration))
                .unwrap_or_default();
            let missing = obligations
                .iter()
                .filter(|member| match (&member.declaration, &member.specialized) {
                    (
                        UnimplementedDeclaration::Function(declared),
                        UnimplementedDeclaration::Function(specialized),
                    ) => {
                        let overridden_in_pass1 = self
                            .resolved_index
                            .zip(entry_declaration)
                            .is_some_and(|(index, _)| {
                                function_target(index, declared).is_some_and(|target| {
                                    functions.iter().any(|edge| edge.overridden == target)
                                })
                            });
                        let implemented_by_body = entry_methods.iter().any(|implementation| {
                            implements_abstract_function(
                                &source,
                                self.libraries,
                                &hierarchy_classifiers,
                                implementation,
                                specialized,
                            )
                        });
                        !(overridden_in_pass1 || implemented_by_body)
                    }
                    (
                        UnimplementedDeclaration::Property(declared),
                        UnimplementedDeclaration::Property(specialized),
                    ) => {
                        let overridden_in_pass1 = self
                            .resolved_index
                            .zip(entry_declaration)
                            .is_some_and(|(index, _)| {
                                property_accessor_target(index, declared, false).is_some_and(
                                    |target| {
                                        properties.iter().any(|edge| edge.overridden == target)
                                    },
                                )
                            });
                        let implemented_by_body = entry_properties.iter().any(|implementation| {
                            implements_abstract_property(&source, implementation, specialized)
                        });
                        !(overridden_in_pass1 || implemented_by_body)
                    }
                    _ => unreachable!("obligation declaration and specialized kind must match"),
                })
                .map(|member| match &member.specialized {
                    UnimplementedDeclaration::Function(function) => {
                        declaration_rendering::declared_function(&source, function)
                    }
                    UnimplementedDeclaration::Property(property) => {
                        declaration_rendering::declared_property(&source, property)
                    }
                })
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                reports.push((entry.span, entry.name.clone(), missing));
            }
        }
        drop(source);
        let enum_name = owner.nested_segment_ref();
        for (span, entry, missing) in reports {
            self.diags.error_named(
                span,
                crate::diag::names::ABSTRACT_MEMBER_NOT_IMPLEMENTED_BY_ENUM_ENTRY,
                format!(
                    "Enum entry '{enum_name}.{entry}' does not implement abstract {}:\n{}",
                    if missing.len() == 1 {
                        "member"
                    } else {
                        "members"
                    },
                    missing.join("\n")
                ),
            );
        }
    }

    fn enum_entry_method_info(
        &mut self,
        class_scope: &CheckerScope<'_>,
        entry_owner: TypeName,
        method: &FunDecl,
    ) -> FunctionInfo {
        let method_scope = class_scope.child(ScopeKind::Function { receiver: None });
        let method_tparams = method_scope
            .visible_tparams()
            .symbolic_extended_with(&method.type_params, &method.type_param_bounds, &|name| {
                self.select_classifier(&method_scope, name).found()
            })
            .alpha_renamed_declaration(
                &method.type_params,
                self.compilation_id,
                self.file_index,
                method.signature_span.lo,
            );
        method_scope.declare_tparams(&method.type_params, &method_tparams, |name| {
            method.reified_type_params.contains(name)
        });
        let receiver = method
            .receiver
            .as_ref()
            .map(|receiver| self.type_ref_ty_silent(&method_scope, receiver));
        let params = method
            .params
            .iter()
            .map(|parameter| {
                semantic_value_parameter_ty(
                    self.type_ref_ty_silent(&method_scope, &parameter.ty),
                    parameter.is_vararg,
                )
            })
            .collect::<Vec<_>>();
        let formals = method
            .type_params
            .iter()
            .filter_map(|parameter| {
                method_tparams
                    .bound(parameter)
                    .ty_param_name()
                    .map(TyParamName::new)
            })
            .collect::<Vec<_>>();
        let formal_bounds = method
            .type_params
            .iter()
            .map(|parameter| {
                let bounds = method
                    .type_param_bounds
                    .iter()
                    .filter(|(owner, _)| owner == parameter)
                    .map(|(_, bound)| self.type_ref_ty_silent(&method_scope, bound))
                    .collect::<Vec<_>>();
                if bounds.is_empty() && method.non_null_type_params.contains(parameter) {
                    vec![Ty::obj("kotlin/Any")]
                } else {
                    bounds
                }
            })
            .collect::<Vec<_>>();
        let generic_sig = (!method.type_params.is_empty()).then(|| GenericSig {
            formals,
            formal_bounds,
            receiver,
            params: params.clone(),
            ret: Ty::Unit,
            return_policy: Default::default(),
        });
        let mut callable_params = params;
        if let Some(receiver) = receiver {
            callable_params.insert(method.context_count.min(callable_params.len()), receiver);
        }
        let kind = if receiver.is_some() {
            FnKind::Extension
        } else {
            FnKind::Member
        };
        let mut callable = LibraryCallable::library(
            entry_owner,
            &method.name,
            callable_params,
            Ty::Unit,
            Ty::Unit,
            "",
        );
        callable.suspend = method.is_suspend();
        callable.context_count = method.context_count;
        callable.generic_sig = generic_sig.clone().map(Box::new);
        let vararg_index = method
            .params
            .iter()
            .position(|parameter| parameter.is_vararg);
        let mut info = FunctionInfo::plain(kind, receiver, callable);
        info.flags.suspend = method.is_suspend();
        info.context_count = method.context_count;
        info.generic_sig = generic_sig;
        info.call_sig.vararg = vararg_index.is_some();
        info.call_sig.vararg_index = vararg_index;
        info
    }

    fn enum_entry_property_info(
        &mut self,
        class_scope: &CheckerScope<'_>,
        entry_owner: TypeName,
        property: &PropDecl,
    ) -> PropertyInfo {
        let property_scope = class_scope.child(ScopeKind::Function { receiver: None });
        let property_tparams = property_scope
            .visible_tparams()
            .symbolic_extended_with(
                &property.type_params,
                &property.type_param_bounds,
                &|name| self.select_classifier(&property_scope, name).found(),
            )
            .alpha_renamed_declaration(
                &property.type_params,
                self.compilation_id,
                self.file_index,
                property.span.lo,
            );
        property_scope.declare_property_tparams(property, &property_tparams);
        let receiver = property
            .receiver
            .as_ref()
            .map(|receiver| self.type_ref_ty_silent(&property_scope, receiver));
        let context_parameters = property
            .context_params
            .iter()
            .map(|parameter| self.type_ref_ty_silent(&property_scope, &parameter.ty))
            .collect::<Vec<_>>();
        let formals = property
            .type_params
            .iter()
            .filter_map(|parameter| {
                property_tparams
                    .bound(parameter)
                    .ty_param_name()
                    .map(TyParamName::new)
            })
            .collect::<Vec<_>>();
        let formal_bounds = property
            .type_params
            .iter()
            .map(|parameter| {
                property
                    .type_param_bounds
                    .iter()
                    .filter(|(owner, _)| owner == parameter)
                    .map(|(_, bound)| self.type_ref_ty_silent(&property_scope, bound))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let generic_sig = (!property.type_params.is_empty()).then(|| GenericSig {
            formals: formals.clone(),
            formal_bounds,
            receiver,
            params: context_parameters.clone(),
            ret: Ty::Unit,
            return_policy: Default::default(),
        });
        let kind = if receiver.is_some() {
            PropKind::MemberExtension
        } else {
            PropKind::Member
        };
        let mut getter = LibraryCallable::library(
            entry_owner,
            &property.name,
            context_parameters.clone(),
            Ty::Unit,
            Ty::Unit,
            "",
        );
        getter.context_count = context_parameters.len();
        getter.generic_sig = generic_sig.map(Box::new);
        PropertyInfo {
            name: property.name.clone(),
            kind,
            receiver,
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals,
            ty: Ty::Unit,
            context_count: context_parameters.len(),
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: Visibility::Public,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: PropertyAccessorAvailability::default(),
            is_final: property.is_final,
            visibility: property.visibility,
            owner: entry_owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: PropertyProducer::KotlinAccessor,
            read_stability: PropertyReadStability::Unstable,
            stores_backing_field: false,
            return_value_status: None,
        }
    }
}
