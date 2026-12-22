//! Publish module extensions under the same package and classifier facets as libraries.

use super::{
    associated_fn_info, fn_info, source_callable, source_property_getter, CallableOwner,
    ModuleSymbols,
};
use crate::frontend::Signature;
use crate::libraries::{
    Callables, FnKind, FunctionInfo, FunctionSet, Origin, PropKind, PropertyInfo, PropertySet,
};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{stored_value_ty, type_name, Ty};

pub(super) struct ExtensionCandidates {
    pub(super) functions: Vec<FunctionInfo>,
    pub(super) properties: Vec<PropertyInfo>,
    pub(super) companions: Callables,
}

impl ModuleSymbols<'_> {
    pub(super) fn extension_candidates(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> ExtensionCandidates {
        let mut overloads = Vec::new();
        let mut properties = Vec::new();
        let mut companion_functions = Vec::new();
        let mut companion_properties = Vec::new();
        // Receiver applicability is selected above this package-scoped source boundary.
        let any = Ty::obj("kotlin/Any");
        if let Some(families) = self.syms.ext_funs.get(name) {
            // `ext_funs` groups overloads by receiver in a hash map; surface them in DECLARATION
            // order — kotlinc's first-declared rule at one scope level — not hash order.
            let mut declared: Vec<(&Ty, &Signature)> = families
                .iter()
                .flat_map(|(recv, sigs)| sigs.iter().map(move |sig| (recv, sig)))
                .collect();
            declared.sort_by_key(|(_, signature)| {
                (
                    signature.source_file.unwrap_or(u32::MAX),
                    signature
                        .source_decl
                        .map_or(u32::MAX, |declaration| declaration.0),
                )
            });
            for (recv, sig) in declared {
                let owner = CallableOwner {
                    internal: crate::types::type_name(""),
                    is_interface: false,
                };
                let origin = Origin::Module {
                    facade: type_name(""),
                };
                // A companion-associated declaration is never an extension of a value of its
                // classifier. A `companion { }` block member belongs to its classifier's
                // namespace; a written `companion fun C.f` is published in its package's
                // companion-extension facet, as a dependency's is, and named only through its
                // classifier once the package is in scope.
                if sig.is_companion_extension() {
                    let Some(classifier) = recv.non_null().obj_internal() else {
                        continue;
                    };
                    let block_owner = sig.is_companion_block_member().then_some(classifier);
                    if namespace.publishes_top_level_callable(sig.package, block_owner) {
                        let published = if block_owner.is_some() {
                            &mut overloads
                        } else {
                            &mut companion_functions
                        };
                        published.push(self.with_declared_inference_policy(associated_fn_info(
                            sig, classifier, owner, name, origin,
                        )));
                    }
                    continue;
                }
                let rank = if recv.non_null().is_ty_param() || recv.non_null() == any {
                    1
                } else {
                    0
                };
                // Surface EVERY overload registered for this (receiver, name) so the resolver's
                // overload picker can choose by arity/argument types (`fun R.f()` vs `fun R.f(x)`).
                if !namespace.publishes_top_level_callable(sig.package, None) {
                    continue;
                }
                // `ext_funs` is keyed by the erased receiver; the candidate carries the declared one.
                let mut function = self.with_declared_inference_policy(fn_info(
                    FnKind::Extension,
                    sig,
                    Some(sig.source_receiver.unwrap_or(*recv)),
                    owner,
                    name,
                    rank,
                    origin,
                ));
                function.callable.declaration_owner =
                    Some(crate::types::SemanticCallableOwner::Package(sig.package));
                overloads.push(function);
            }
        }
        for ((_, property_name), signatures) in &self.syms.ext_props {
            if property_name != name {
                continue;
            }
            for property in signatures {
                // A `companion { }` block member belongs to its classifier's namespace; a written
                // `companion val C.p` is published in its package's companion-extension facet,
                // named only through its classifier.
                let associated_classifier = if property.is_companion_extension {
                    let Some(classifier) = property.receiver.non_null().obj_internal() else {
                        continue;
                    };
                    Some(classifier)
                } else {
                    None
                };
                let block_owner =
                    associated_classifier.filter(|_| property.is_companion_block_member);
                if !namespace.publishes_top_level_callable(property.package, block_owner)
                    || (property.visibility.is_private()
                        && self.source_file != Some(property.source.0))
                {
                    continue;
                }
                let owner = self
                    .syms
                    .ext_prop_facades_by_decl
                    .get(&property.source)
                    .copied()
                    .unwrap_or_else(|| type_name(""));
                // An associated property's accessors take no classifier parameter.
                let receiver = associated_classifier.is_none().then_some(property.receiver);
                let mut getter_params = property.context_params.clone();
                getter_params.extend(receiver);
                let mut getter = source_property_getter(
                    owner,
                    property.getter_name.clone(),
                    getter_params.clone(),
                    property.ty,
                    false,
                );
                if associated_classifier.is_none() {
                    getter.declaration_owner = Some(crate::types::SemanticCallableOwner::Package(
                        property.package,
                    ));
                }
                let mut setter = property.setter_name.as_ref().map(|setter_name| {
                    let mut params = getter_params.clone();
                    params.push(stored_value_ty(property.ty));
                    let mut setter =
                        source_callable(owner, setter_name.clone(), params, Ty::Unit, false);
                    setter.declaration_owner = getter.declaration_owner;
                    setter
                });
                if let Some(mut generic) = property.generic_signature() {
                    generic.receiver = receiver;
                    getter.generic_sig = Some(Box::new(generic.clone()));
                    if let Some(setter) = &mut setter {
                        setter.generic_sig =
                            Some(Box::new(generic.for_property_setter(property.ty)));
                    }
                }
                let published = if associated_classifier.is_some() && block_owner.is_none() {
                    &mut companion_properties
                } else {
                    &mut properties
                };
                published.push(PropertyInfo {
                    stores_backing_field: false,
                    return_value_status: None,
                    name: property_name.clone(),
                    kind: if associated_classifier.is_some() {
                        PropKind::TopLevel
                    } else {
                        PropKind::Extension
                    },
                    receiver,
                    associated_classifier,
                    associated_access_owner: block_owner,
                    companion_associated: associated_classifier.is_some(),
                    formals: crate::types::TyParamName::all(&property.formals),
                    formal_bounds: property
                        .formal_bounds
                        .iter()
                        .copied()
                        .map(|bound| vec![bound])
                        .collect(),
                    ty: property.ty,
                    context_count: property.context_params.len(),
                    context_param_names: Vec::new(),
                    context_parameter_identities: Vec::new(),
                    getter,
                    setter: setter.map(Box::new),
                    setter_visibility: property.visibility,
                    setter_parameter_name: None,
                    is_const: property.is_const,
                    implicit_integer_coercion: false,
                    compile_time_constant: property.compile_time_constant.clone(),
                    metadata_constant_read: false,
                    deprecated_hidden: false,
                    accessor_availability: Default::default(),
                    is_final: false,
                    visibility: property.visibility,
                    owner,
                    receiver_rank: 0,
                    source_key: Some(property.source),
                    stable_declaration: property.stable_declaration,
                    source_visible: true,
                    getter_declaration: None,
                    setter_declaration: None,
                    source_member: None,
                    producer: crate::libraries::PropertyProducer::KotlinAccessor,
                    read_stability: crate::libraries::PropertyReadStability::Unstable,
                });
            }
        }
        companion_functions.retain(|function| self.sees_function(function));
        companion_properties.retain(|property| self.sees_property(property));
        ExtensionCandidates {
            functions: overloads,
            properties,
            companions: Callables::from_parts(
                FunctionSet {
                    overloads: companion_functions,
                },
                PropertySet {
                    overloads: companion_properties,
                },
            ),
        }
    }
}
