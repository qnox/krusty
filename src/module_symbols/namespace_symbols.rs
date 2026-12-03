//! Callable and classifier facets published by the current module in a queried namespace.

use crate::frontend::Signature;
use crate::libraries::{
    FnKind, FunctionInfo, FunctionSet, Origin, PropKind, PropertyInfo, PropertySet,
};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{stored_value_ty, type_name, Ty, TypeName};

use super::{fn_info, source_callable, source_property_getter, CallableOwner, ModuleSymbols};

impl ModuleSymbols<'_> {
    pub(super) fn namespace_symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::rc::Rc<crate::libraries::ResolvedSymbols> {
        use crate::libraries::{Callables, ResolvedSymbols};
        if self.syms.module_cache_enabled() {
            if let Some(record) = self
                .syms
                .module_symbol_cache
                .borrow()
                .get(&(self.source_file, namespace))
                .and_then(|symbols| symbols.get(name))
            {
                return record.clone();
            }
        }
        // Classifier: a module class at the fqn. Callables: `functions(name, receiver)` — members (always
        // visible on their type) plus the module's top-level/extension functions when the fqn's package is
        // their declaring package (a same-file function has no recorded facade — it lives in the file's own
        // package, which the resolver queries as the same-package candidate fqn).
        let declaration = namespace.existing_classifier(name);
        let type_alias = self.type_alias_at(namespace, name);
        let classifier_name = type_alias
            .as_ref()
            .map(|alias| alias.target)
            .or_else(|| declaration.filter(|&internal| self.classifier_record(internal).is_some()));
        let classifier = classifier_name.and_then(|internal| self.classifier_record(internal));
        let classifier_declaration = type_alias
            .map(crate::libraries::ClassifierDeclaration::TypeAlias)
            .or_else(|| {
                classifier_name.and_then(|_| {
                    declaration.map(crate::libraries::ClassifierDeclaration::Ordinary)
                })
            });
        let name = name.to_string();
        let associated_owner = match namespace {
            SymbolNamespace::Classifier(owner) => Some(owner),
            SymbolNamespace::Package(_) => None,
        };
        let package = match namespace {
            SymbolNamespace::Package(package) => Some(package),
            SymbolNamespace::Classifier(_) => None,
        };
        let mut companion_functions = Vec::new();
        let mut companion_properties = Vec::new();
        let mut overloads = if package.is_some() && self.syms.funs.contains_key(&name) {
            self.top_level_overloads(&name)
                .into_iter()
                .filter(|function| {
                    function
                        .source_key
                        .and_then(|(file, decl)| {
                            self.syms.funs.get(&name).and_then(|signatures| {
                                signatures.iter().find(|signature| {
                                    signature.source_file == Some(file)
                                        && signature.source_decl.is_some_and(|id| id.0 == decl)
                                })
                            })
                        })
                        .is_some_and(|signature| {
                            package.is_some_and(|package| package == signature.package)
                        })
                })
                .collect()
        } else {
            Vec::new()
        };
        // Receiver applicability is selected above this package-scoped source boundary.
        let any = Ty::obj("kotlin/Any");
        if let Some(families) = self.syms.ext_funs.get(&name) {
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
                    let classifier = recv.non_null().obj_internal();
                    if sig.is_companion_block_member() {
                        if let Some(classifier) =
                            associated_owner.filter(|owner| classifier == Some(*owner))
                        {
                            overloads
                                .push(associated_fn_info(sig, classifier, owner, &name, origin));
                        }
                    } else if let Some(classifier) =
                        classifier.filter(|_| package.is_some_and(|package| package == sig.package))
                    {
                        companion_functions
                            .push(associated_fn_info(sig, classifier, owner, &name, origin));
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
                if !package.is_some_and(|package| package == sig.package) {
                    continue;
                }
                // `ext_funs` is keyed by the erased receiver; the candidate carries the declared one.
                overloads.push(fn_info(
                    FnKind::Extension,
                    sig,
                    Some(sig.source_receiver.unwrap_or(*recv)),
                    owner,
                    &name,
                    rank,
                    origin,
                ));
            }
        }
        let mut properties = Vec::new();
        // `import Owner.member` makes an object's ordinary member a receiver-less callable in the
        // import scope; dispatch still targets the singleton. Normalize it here, at the provider
        // boundary, so the checker sees the same `FunctionInfo` shape as a dependency object member
        // and ordinary overload selection remains origin-neutral.
        if let SymbolNamespace::Classifier(owner) = namespace {
            if let Some(classifier) = self.classifier_record(owner).filter(|ty| ty.is_object()) {
                let singleton = crate::libraries::SingletonDispatch { classifier: owner };
                let imported = classifier
                    .declared_callables
                    .get(&name)
                    .cloned()
                    .unwrap_or_default();
                let (imported_functions, imported_properties) = imported.into_parts();
                for mut function in imported_functions.overloads {
                    if function.kind == FnKind::Member {
                        function.kind = FnKind::TopLevel;
                        function.receiver = None;
                    }
                    function.source_key = None;
                    function.callable.singleton_dispatch = Some(Box::new(singleton));
                    overloads.push(function);
                }
                for mut property in imported_properties.overloads {
                    match property.kind {
                        PropKind::Member => {
                            property.kind = PropKind::TopLevel;
                            property.receiver = None;
                        }
                        PropKind::MemberExtension => property.kind = PropKind::Extension,
                        PropKind::Extension | PropKind::TopLevel => {}
                    }
                    property.getter.singleton_dispatch = Some(Box::new(singleton));
                    if let Some(setter) = &mut property.setter {
                        setter.singleton_dispatch = Some(Box::new(singleton));
                    }
                    properties.push(property);
                }
            }
        }
        for (&source, property) in &self.syms.source_props {
            if property.name != name
                || !package.is_some_and(|package| package == property.package)
                || (property.visibility.is_private() && self.source_file != Some(source.0))
            {
                continue;
            }
            let owner = self
                .syms
                .prop_facades_by_decl
                .get(&source)
                .copied()
                .unwrap_or_else(|| type_name(""));
            let getter = source_property_getter(
                owner,
                crate::names::property_getter_name(&name),
                property.context_params.clone(),
                property.ty,
                false,
            );
            let setter = property.is_var.then(|| {
                let mut params = property.context_params.clone();
                params.push(stored_value_ty(property.ty));
                source_callable(
                    owner,
                    crate::names::property_setter_name(&name),
                    params,
                    Ty::Unit,
                    false,
                )
            });
            // An explicit backing field is a stable source-level smart-cast only while this
            // compilation can see the final property's declaration. The accessor ABI and metadata
            // remain nominal (`property.ty`); only the selected read expression gets the narrower
            // field type.
            let read_ty = (self.source_file == Some(source.0))
                .then_some(property.storage_ty)
                .flatten()
                .filter(|ty| !ty.mentions_pending() && !ty.mentions_error())
                .unwrap_or(property.ty);
            properties.push(PropertyInfo {
                stores_backing_field: false,
                return_value_status: None,
                name: name.clone(),
                kind: PropKind::TopLevel,
                receiver: None,
                associated_classifier: None,
                associated_access_owner: None,
                companion_associated: false,
                formals: crate::types::TyParamName::all(&property.formals),
                ty: read_ty,
                context_count: property.context_params.len(),
                context_param_names: property.context_param_names.clone(),
                context_parameter_identities: property.context_parameter_identities.clone(),
                getter,
                setter: setter.map(Box::new),
                setter_visibility: property.setter_visibility,
                setter_parameter_name: property.setter_parameter_name.clone(),
                is_const: property.is_const,
                implicit_integer_coercion: property.implicit_integer_coercion,
                compile_time_constant: property.compile_time_constant.clone(),
                metadata_constant_read: false,
                deprecated_hidden: false,
                accessor_availability: Default::default(),
                is_final: true,
                visibility: property.visibility,
                owner,
                receiver_rank: 0,
                source_key: Some(source),
                stable_declaration: property.stable_declaration,
                source_visible: true,
                getter_declaration: None,
                setter_declaration: None,
                source_member: None,
                producer: crate::libraries::PropertyProducer::KotlinAccessor,
                read_stability: property.read_stability,
            });
        }
        for ((_, property_name), signatures) in &self.syms.ext_props {
            if property_name != &name {
                continue;
            }
            for property in signatures {
                // A `companion { }` block member belongs to its classifier's namespace; a written
                // `companion val C.p` is published in its package's companion-extension facet,
                // named only through its classifier.
                let classifier = property.receiver.non_null().obj_internal();
                let associated_classifier = if !property.is_companion_extension {
                    None
                } else if property.is_companion_block_member {
                    let Some(classifier) =
                        associated_owner.filter(|owner| classifier == Some(*owner))
                    else {
                        continue;
                    };
                    Some(classifier)
                } else {
                    let Some(classifier) = classifier else {
                        continue;
                    };
                    Some(classifier)
                };
                let namespaced_block_member =
                    associated_classifier.is_some() && property.is_companion_block_member;
                if (!namespaced_block_member
                    && !package.is_some_and(|package| package == property.package))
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
                let mut getter_params = receiver.into_iter().collect::<Vec<_>>();
                getter_params.extend(property.context_params.iter().copied());
                let mut getter = source_property_getter(
                    owner,
                    property.getter_name.clone(),
                    getter_params.clone(),
                    property.ty,
                    false,
                );
                let mut setter = property.setter_name.as_ref().map(|setter_name| {
                    let mut params = getter_params.clone();
                    params.push(stored_value_ty(property.ty));
                    source_callable(owner, setter_name.clone(), params, Ty::Unit, false)
                });
                if let Some(mut generic) = property.generic_signature() {
                    generic.receiver = receiver;
                    getter.generic_sig = Some(Box::new(generic.clone()));
                    if let Some(setter) = &mut setter {
                        let mut setter_generic = generic;
                        setter_generic.params.push(property.ty);
                        setter_generic.ret = Ty::Unit;
                        setter.generic_sig = Some(Box::new(setter_generic));
                    }
                }
                let published = if associated_classifier.is_some() && !namespaced_block_member {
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
                    associated_access_owner: associated_classifier
                        .filter(|_| property.is_companion_block_member),
                    companion_associated: associated_classifier.is_some(),
                    formals: crate::types::TyParamName::all(&property.formals),
                    ty: property.ty,
                    context_count: property.context_params.len(),
                    context_param_names: Vec::new(),
                    context_parameter_identities: Vec::new(),
                    getter,
                    setter: setter.map(Box::new),
                    setter_visibility: property.visibility,
                    setter_parameter_name: None,
                    is_const: false,
                    implicit_integer_coercion: false,
                    compile_time_constant: None,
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
        // A refined common fragment sees only its own declarations and those of the fragments it
        // refines: the platform declarations that refine it are no candidates there.
        let classifier_hidden = classifier.as_ref().is_some_and(|classifier| {
            !self.syms.source_fragments.sees(
                self.source_file,
                classifier.source_file,
                classifier.stable_declaration,
            )
        });
        let (classifier_name, classifier_declaration, classifier) = if classifier_hidden {
            (None, None, None)
        } else {
            (classifier_name, classifier_declaration, classifier)
        };
        overloads.retain(|function| self.sees_function(function));
        properties.retain(|property| self.sees_property(property));
        let callables = match (overloads.is_empty(), properties.is_empty()) {
            (false, false) => Callables::Both {
                functions: FunctionSet { overloads },
                properties: PropertySet {
                    overloads: properties,
                },
            },
            (false, true) => Callables::Functions(FunctionSet { overloads }),
            (true, false) => Callables::Properties(PropertySet {
                overloads: properties,
            }),
            (true, true) => Callables::None,
        };
        let importable_declaration = match namespace {
            SymbolNamespace::Package(package) => {
                crate::types::existing_type_name_child(package, &name)
                    .is_some_and(|identity| self.syms.source_alias_fqns.contains_key(&identity))
            }
            SymbolNamespace::Classifier(owner) => {
                self.classifier_record(owner).is_some_and(|classifier| {
                    classifier.is_enum_entry(&name)
                        || classifier.constants.contains_key(&name)
                        || classifier
                            .companion_object
                            .as_ref()
                            .is_some_and(|(field, _)| field == &name)
                })
            }
        };
        let record = std::rc::Rc::new(ResolvedSymbols {
            builtin_classifier: false,
            classifier_name,
            classifier_declaration,
            classifier,
            callables,
            companion_extensions: Callables::from_parts(
                crate::libraries::FunctionSet {
                    overloads: companion_functions,
                },
                crate::libraries::PropertySet {
                    overloads: companion_properties,
                },
            ),
            importable_declaration,
        });
        if self.syms.module_cache_enabled() {
            self.syms
                .module_symbol_cache
                .borrow_mut()
                .entry((self.source_file, namespace))
                .or_default()
                .insert(name, record.clone());
        }
        record
    }
}

/// The receiver-less classifier-coordinate candidate of a companion-associated declaration of
/// `classifier`: its declared receiver names the classifier and is not a value parameter.
fn associated_fn_info(
    sig: &Signature,
    classifier: TypeName,
    owner: CallableOwner,
    name: &str,
    origin: Origin,
) -> FunctionInfo {
    let mut function = fn_info(FnKind::TopLevel, sig, None, owner, name, 0, origin);
    function.associated_classifier = Some(classifier);
    function.associated_access_owner = sig.is_companion_block_member().then_some(classifier);
    function.callable.source_receiver = None;
    if let Some(signature) = function.generic_sig.as_mut() {
        signature.receiver = None;
    }
    if let Some(signature) = function.callable.generic_sig.as_mut() {
        signature.receiver = None;
    }
    function
}
