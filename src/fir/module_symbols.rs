//! Finalized current-module declarations exposed to Pass-2 resolution.
//!
//! Stable classifiers, constructors, functions, properties, constants, enum entries, companions,
//! and top-level declarations are projected from [`ResolvedModuleIndex`]. This provider contains
//! no legacy source symbol table, AST declaration ids, source ranges, target accessor names, or
//! physical storage decisions.

use crate::libraries::{
    CallSig, Callables, ClassifierFacet, FnFlags, FnKind, FunctionInfo, FunctionSet,
    GenericReturnPolicy, GenericSig, InlineKind, LibraryCallable, LibraryMember, MemberRealization,
    Origin, ParamList, PropKind, PropertyInfo, PropertySet, ResolvedSymbols,
};
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{stored_value_ty, Ty, TyKind, TypeName};

use super::{
    DeclarationFlags, DeclarationId, DeclarationKind, DeclaredReceiver, ResolvedModuleIndex,
    ResolvedTy, SourceFileId,
};

mod declaration_names;

#[cfg(test)]
mod declaration_name_tests;
#[cfg(test)]
mod unfinalized_classifier_tests;

fn property_read_stability(
    flags: DeclarationFlags,
    open: bool,
    contextual: bool,
) -> crate::libraries::PropertyReadStability {
    use crate::libraries::{PropertyGetterKind, PropertyReadStability};

    let getter = if flags.has(DeclarationFlags::EXTERNAL) || flags.has(DeclarationFlags::EXPECT) {
        PropertyGetterKind::Unavailable
    } else if flags.has(DeclarationFlags::DELEGATED) {
        PropertyGetterKind::Delegated
    } else if flags.has(DeclarationFlags::CUSTOM_GETTER) {
        PropertyGetterKind::Custom
    } else {
        PropertyGetterKind::Default
    };
    PropertyReadStability::from_declaration(
        flags.has(DeclarationFlags::MUTABLE) || flags.has(DeclarationFlags::LATEINIT),
        getter,
        open,
        contextual,
    )
}

/// Whether a member property declaration cannot be overridden. The one finality rule for source
/// properties, shared by the provider-published member and the body-local read.
fn member_property_is_final(flags: DeclarationFlags, is_interface: bool) -> bool {
    flags.has(DeclarationFlags::FINAL)
        || (!is_interface
            && !flags.has(DeclarationFlags::OPEN)
            && !flags.has(DeclarationFlags::ABSTRACT)
            && !flags.has(DeclarationFlags::OVERRIDE))
}

/// The stability of a member property read from its declaration header: an overridable default
/// getter is stable only through a final receiver, exactly as for a provider-published member.
pub(crate) fn member_property_read_stability(
    flags: DeclarationFlags,
    is_interface: bool,
    contextual: bool,
) -> crate::libraries::PropertyReadStability {
    property_read_stability(
        flags,
        !member_property_is_final(flags, is_interface),
        contextual,
    )
}

/// Pass-2 current-module provider. Its type deliberately cannot retain the Pass-1 symbol table.
pub(crate) struct StreamedModuleSymbols<'a> {
    index: &'a ResolvedModuleIndex,
    source_file: Option<u32>,
    cache: StreamedModuleProjectionCacheRef<'a>,
}

enum StreamedModuleProjectionCacheRef<'a> {
    Owned(std::rc::Rc<StreamedModuleProjectionCache>),
    Borrowed(&'a StreamedModuleProjectionCache),
}

impl StreamedModuleProjectionCacheRef<'_> {
    fn get(&self) -> &StreamedModuleProjectionCache {
        match self {
            Self::Owned(cache) => cache,
            Self::Borrowed(cache) => cache,
        }
    }
}

/// Transient semantic projections shared by the bounded checkers of one Pass-2 source stream.
/// The cache contains no syntax, source coordinates, or temporary signature graph. Publishing a
/// new body-local declaration changes the stable index size and invalidates every earlier
/// projection, while publishing checked local headers onto already-allocated declarations updates
/// existing entries in place and requires an explicit [`Self::invalidate`]. The symbol records one
/// source view built, by name. A source view sees its own declarations, so it is part of the key.
type SymbolRecords = crate::fx_hash::HashMap<
    (Option<u32>, SymbolNamespace),
    crate::fx_hash::HashMap<Box<str>, std::sync::Arc<ResolvedSymbols>>,
>;

#[derive(Default)]
pub(crate) struct StreamedModuleProjectionCache {
    declaration_count: std::cell::Cell<usize>,
    classifiers: std::cell::RefCell<
        crate::fx_hash::HashMap<DeclarationId, std::sync::Arc<crate::libraries::LibraryType>>,
    >,
    records: std::cell::RefCell<SymbolRecords>,
}

impl StreamedModuleProjectionCache {
    pub(crate) fn invalidate(&self) {
        self.classifiers.borrow_mut().clear();
        self.records.borrow_mut().clear();
    }

    fn prepare(&self, declaration_count: usize) {
        if self.declaration_count.get() == declaration_count {
            return;
        }
        self.invalidate();
        self.declaration_count.set(declaration_count);
    }
}

/// Receiver and context shape of a property whose signature could not be published.
struct PropertyProjectionShape {
    receiver: Option<Ty>,
    context_count: usize,
    owner_is_annotation: bool,
}

/// The name of a property's getter. An annotation class's property is read through a method named
/// after the property; any other property through its `get` accessor.
fn projected_getter_name(name: &str, owner_is_annotation: bool) -> String {
    if owner_is_annotation {
        name.to_owned()
    } else {
        crate::names::property_getter_name(name)
    }
}

impl<'a> StreamedModuleSymbols<'a> {
    pub(crate) fn for_file(index: &'a ResolvedModuleIndex, source_file: u32) -> Self {
        Self {
            index,
            source_file: Some(source_file),
            cache: StreamedModuleProjectionCacheRef::Owned(std::rc::Rc::new(
                StreamedModuleProjectionCache::default(),
            )),
        }
    }

    pub(crate) fn for_file_with_cache(
        index: &'a ResolvedModuleIndex,
        source_file: u32,
        cache: &'a StreamedModuleProjectionCache,
    ) -> Self {
        cache.prepare(index.declaration_count());
        Self {
            index,
            source_file: Some(source_file),
            cache: StreamedModuleProjectionCacheRef::Borrowed(cache),
        }
    }

    pub(crate) fn declares_top_level(&self, name: &str) -> bool {
        self.index
            .top_level_declarations_named(name)
            .iter()
            .any(|declaration| {
                self.index
                    .declaration_header(*declaration)
                    .is_some_and(|header| {
                        header.kind == DeclarationKind::Function && header.owner.is_none()
                    })
            })
    }

    pub(crate) fn type_alias_binding(
        &self,
        identity: TypeName,
    ) -> Option<crate::libraries::AliasExpansion> {
        let header = self.index.type_alias_by_identity(identity)?;
        Some(crate::libraries::AliasExpansion {
            identity: header.identity,
            declaration_name: header.declaration_name.clone().map(std::sync::Arc::new),
            target: header.target,
            formals: self
                .index
                .type_alias_substitution_formals(header.declaration)?,
            expansion: header.expansion.get(),
            expansion_spelling: header.expansion_spelling.clone(),
        })
    }

    /// Apply exact checked source parent types for diagnostics that inspect written inheritance.
    /// Target and synthetic hierarchy edges need not correspond to a source parent occurrence.
    pub(crate) fn checked_written_parents(&self, receiver: Ty) -> Option<Vec<Ty>> {
        let owner = receiver.kotlin_class_internal()?;
        let declaration = self.index.classifier_in_source(owner, self.source_file)?;
        let parents = self
            .index
            .classifier_header(declaration)?
            .checked_parents
            .as_ref()?;
        let shape = self.stable_classifier(owner)?;
        let templates = parents
            .explicit_superclass
            .into_iter()
            .chain(parents.supertypes.iter().copied().flatten())
            .map(|parent| parent.get())
            .collect::<Vec<_>>();
        Some(crate::assignable::applied_supertype_templates(
            &shape.type_parameters,
            &templates,
            receiver,
        ))
    }

    /// The `actual typealias` of the `expect` classifier `internal`, whichever source sees the
    /// alias: a common source types the `expect` classifier as its own, yet every target realizes
    /// what the alias names.
    pub(crate) fn expect_actual_alias(
        &self,
        internal: TypeName,
    ) -> Option<crate::libraries::AliasExpansion> {
        self.index
            .source_fragments()
            .is_aliased_expect(internal)
            .then(|| self.type_alias_binding(internal))
            .flatten()
    }

    pub(crate) fn actualized_alias_callable(
        &self,
        declaration: DeclarationId,
    ) -> Option<crate::source::ActualizedAliasCallable> {
        self.index
            .source_fragments()
            .actualized_alias_callable(declaration)
    }

    /// The type-alias declaration occupying one provider key. Top-level aliases use the package's
    /// ordinary semantic child identity; nested aliases are declarations in their owner's Kotlin
    /// type namespace and deliberately do not use the backend `$` nested-class identity.
    fn type_alias_at(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> Option<crate::libraries::AliasExpansion> {
        let header = match namespace {
            SymbolNamespace::Package(package) => {
                let identity = crate::types::existing_type_name_child(package, name)?;
                let header = self.index.type_alias_by_identity(identity)?;
                let declared_in = self
                    .index
                    .declaration_anchor(header.declaration)
                    .map(|anchor| anchor.source.raw());
                if !self
                    .index
                    .source_sees(self.source_file, declared_in, Some(header.declaration))
                {
                    return None;
                }
                header
            }
            SymbolNamespace::Classifier(owner) => {
                self.index.type_alias_in_classifier(owner, name)?
            }
        };
        Some(crate::libraries::AliasExpansion {
            identity: header.identity,
            declaration_name: header.declaration_name.clone().map(std::sync::Arc::new),
            target: header.target,
            formals: self
                .index
                .type_alias_substitution_formals(header.declaration)?,
            expansion: header.expansion.get(),
            expansion_spelling: header.expansion_spelling.clone(),
        })
    }

    pub(crate) fn type_parameter_extra_bounds(&self, identity: &str) -> Vec<Ty> {
        let mut bounds = self.type_parameter_bounds(identity);
        if !bounds.is_empty() {
            bounds.remove(0);
        }
        bounds
    }

    pub(crate) fn type_parameter_bounds(&self, identity: &str) -> Vec<Ty> {
        self.index
            .type_parameter_declared_bounds(identity)
            .unwrap_or_default()
    }

    fn property_context_parameter_names(
        &self,
        declaration: DeclarationId,
        context_count: usize,
    ) -> Vec<String> {
        if context_count == 0 {
            return Vec::new();
        }
        let property = self
            .index
            .property_for_declaration(declaration)
            .expect("a published property retains its stable identity");
        (0..context_count)
            .map(|ordinal| {
                let parameter = self
                    .index
                    .property_context_parameter(property, ordinal as u32)
                    .expect("a published property getter retains every context identity");
                match parameter.kind {
                    crate::types::ContextParameterKind::Named
                    | crate::types::ContextParameterKind::Anonymous => {
                        parameter.source_name.to_string()
                    }
                    crate::types::ContextParameterKind::LegacyReceiver => String::new(),
                    crate::types::ContextParameterKind::None => {
                        panic!("a property context prefix cannot contain an ordinary parameter")
                    }
                }
            })
            .collect()
    }

    fn property_context_parameter_identities(
        &self,
        declaration: DeclarationId,
        context_count: usize,
    ) -> Vec<crate::fir::ResolvedParameterIdentity> {
        if context_count == 0 {
            return Vec::new();
        }
        let property = self
            .index
            .property_for_declaration(declaration)
            .expect("a published property retains its stable identity");
        self.index
            .property_context_parameter_identities(property)
            .expect("a published property retains every typed context identity")
            .into_vec()
    }

    fn property_setter_parameter_name(
        &self,
        declaration: DeclarationId,
        _context_count: usize,
    ) -> Option<String> {
        let property = self.index.property_for_declaration(declaration)?;
        match self.index.property_setter_parameter_identity(property)? {
            crate::fir::ResolvedParameterIdentity::Source(name) => Some(name.to_string()),
            crate::fir::ResolvedParameterIdentity::PropertySetterValue => None,
            _ => panic!("a property setter value must retain its exact semantic identity"),
        }
    }

    pub(crate) fn annotation_retention(
        &self,
        classifier: TypeName,
    ) -> Option<crate::types::AnnotationRetention> {
        self.index.annotation_retention(classifier)
    }

    pub(crate) fn annotation_targets(&self) -> &'a crate::types::DeclaredTargetPolicies {
        self.index.annotation_targets()
    }

    /// Whether this provider's source sees one current-module declaration.
    fn sees_declaration(&self, declaration: Option<DeclarationId>) -> bool {
        declaration.is_none_or(|declaration| {
            let declared_in = self
                .index
                .declaration_anchor(declaration)
                .map(|anchor| anchor.source.raw());
            self.index
                .source_sees(self.source_file, declared_in, Some(declaration))
        })
    }

    /// A refined common fragment constructs an `actual` class only through the constructors its
    /// `expect` declares.
    fn with_visible_constructors(
        &self,
        classifier: std::sync::Arc<crate::libraries::LibraryType>,
    ) -> std::sync::Arc<crate::libraries::LibraryType> {
        let seen =
            |constructor: &LibraryMember| self.sees_declaration(constructor.stable_declaration);
        if classifier.constructors.iter().all(seen) {
            return classifier;
        }
        let mut visible = (*classifier).clone();
        visible.constructors.retain(seen);
        std::sync::Arc::new(visible)
    }

    /// Project one current-module classifier from finalized declaration headers.
    ///
    /// Every result is rebuilt from stable headers and declaration identities.
    fn stable_classifier(
        &self,
        internal: TypeName,
    ) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
        let cache = self.cache.get();
        cache.prepare(self.index.declaration_count());
        let owner = self
            .index
            .classifier_in_source(internal, self.source_file)?;
        if let Some(classifier) = cache.classifiers.borrow().get(&owner) {
            return Some(classifier.clone());
        }
        let declaration_header = self.index.declaration_header(owner)?;
        // A declaration identity alone is sufficient for lexical binding, but hierarchy and member
        // projection require the complete semantic classifier header. Deferred body-local shapes
        // stay on the checker-owned overlay until that contract is available. A header without
        // its type-parameter layout did not finalize: projecting it would publish an empty
        // type-parameter list.
        let classifier_header = self.index.classifier_header(owner)?;
        self.index.classifier_type_arguments(owner)?;
        let anchor = self.index.declaration_anchor(owner)?;
        let flags = declaration_header.flags;
        let mut projected = crate::libraries::LibraryType::declaration_header();

        projected.declaration_name = classifier_header.declaration_name.clone();
        projected.is_kotlin = true;
        projected.access = declaration_header.visibility.into();
        projected.source_file = Some(anchor.source.raw());
        projected.stable_declaration = Some(owner);
        projected.is_nested = declaration_header.owner.is_some_and(|owner| {
            self.index.declaration_header(owner).is_some_and(|owner| {
                matches!(
                    owner.kind,
                    DeclarationKind::Classifier | DeclarationKind::EnumEntry
                )
            })
        });
        projected.outer_instance = flags
            .has(DeclarationFlags::INNER)
            .then(|| {
                declaration_header
                    .owner
                    .and_then(|declaration| self.index.classifier_header(declaration))
                    .map(|classifier| classifier.classifier)
                    .or_else(|| internal.nested_owner())
            })
            .flatten();
        projected.kind = if flags.has(DeclarationFlags::ANNOTATION_CLASS) {
            crate::libraries::TypeKind::Annotation
        } else if flags.has(DeclarationFlags::SINGLETON) {
            crate::libraries::TypeKind::Object
        } else if flags.has(DeclarationFlags::ENUM) {
            crate::libraries::TypeKind::Enum
        } else if flags.has(DeclarationFlags::INTERFACE) {
            crate::libraries::TypeKind::Interface
        } else {
            crate::libraries::TypeKind::Class
        };
        projected.inheritance.is_abstract =
            flags.has(DeclarationFlags::ABSTRACT) || flags.has(DeclarationFlags::INTERFACE);
        projected.inheritance.is_extensible =
            !flags.has(DeclarationFlags::INTERFACE) && !flags.has(DeclarationFlags::FINAL);
        projected.sam_eligible = flags.has(DeclarationFlags::FUN_INTERFACE);
        projected.is_data = flags.has(DeclarationFlags::DATA);
        projected.is_full_value = flags.has(DeclarationFlags::FULL_VALUE);
        projected.annotations = self
            .index
            .declaration_annotations(owner)
            .iter()
            .map(|&annotation| crate::types::ResolvedAnnotation {
                annotation,
                arguments: Vec::new(),
                facts: Default::default(),
                written: None,
            })
            .collect();
        let mut supertype_templates = classifier_header
            .declared_supertypes()
            .map(|supertype| supertype.get())
            .collect::<Vec<_>>();
        if classifier_header.superclass.is_none() && internal != crate::types::wk::any() {
            // Kotlin's root class is implicit in source syntax, including for a class that lists
            // only interfaces. Publish that ordinary semantic edge from the source provider so the
            // core hierarchy finds Any members without a resolver or value-class special case.
            supertype_templates.push(Ty::obj_name(crate::types::wk::any()));
        }
        projected.callable_signatures = supertype_templates
            .iter()
            .copied()
            .filter(|supertype| supertype.non_null().is_fun())
            .collect();
        projected.callable_signature = projected.callable_signatures.first().copied();
        // Beside its callable shape, a function supertype is an edge to the function classifier it
        // instantiates (`suspend () -> R` extends `SuspendFunction0<R>`), whose `invoke` an
        // override implements.
        projected.supertype_templates = supertype_templates
            .into_iter()
            .map(crate::libraries::function_classifiers::supertype_classifier)
            .collect();
        projected.supertypes = projected
            .supertype_templates
            .iter()
            .filter_map(|supertype| supertype.non_null().obj_internal())
            .collect::<Vec<_>>()
            .into();
        projected.sealed_subclasses = classifier_header.sealed_subclasses.to_vec().into();
        projected.companion_object =
            self.companion_classifier(owner)
                .map(|(declaration, classifier)| {
                    (
                        self.index
                            .declaration_name(declaration)
                            .unwrap_or("Companion")
                            .to_owned(),
                        classifier,
                    )
                });
        projected.constants.clear();
        projected.enum_entries.clear();
        for declaration in self.index.owned_declarations(owner).iter().copied() {
            let Some(header) = self.index.declaration_header(declaration) else {
                continue;
            };
            match header.kind {
                DeclarationKind::Property => {
                    if flags.has(DeclarationFlags::VALUE)
                        && header.flags.has(DeclarationFlags::PROPERTY_PARAMETER)
                    {
                        projected.value_underlying = self
                            .index
                            .signature(declaration)
                            .map(|signature| signature.result.get());
                        projected.value_declaration = projected
                            .value_underlying
                            .zip(self.index.declaration_name(declaration))
                            .zip(self.index.own_type_parameter_types(owner))
                            .map(|((underlying, property), type_parameters)| {
                                crate::types::DeclaredValueClass {
                                    property: property.into(),
                                    underlying,
                                    type_parameters,
                                }
                            });
                    }
                    let Some((name, value)) = self
                        .index
                        .declaration_name(declaration)
                        .zip(self.index.compile_time_constant(declaration))
                    else {
                        continue;
                    };
                    projected.constants.insert(name.to_owned(), value.clone());
                }
                DeclarationKind::EnumEntry => {
                    if let Some(name) = self.index.declaration_name(declaration) {
                        projected.enum_entries.push(name.to_owned());
                    }
                }
                _ => {}
            }
        }

        let parameters = self.index.classifier_type_arguments(owner)?;
        let parameter_names = parameters
            .iter()
            .map(|parameter| {
                self.index
                    .type_parameter_semantic_name(*parameter)
                    .unwrap_or("")
                    .to_owned()
            })
            .collect::<Vec<_>>();
        let parameter_bounds = parameters
            .iter()
            .map(|parameter| {
                self.index
                    .type_parameter_header(*parameter)
                    .map(|header| header.bounds.iter().map(|bound| bound.ty.get()).collect())
                    .unwrap_or_default()
            })
            .collect::<Vec<Vec<Ty>>>();
        let parameter_variances = parameters
            .iter()
            .map(|parameter| {
                self.index
                    .type_parameter_header(*parameter)
                    .map_or(crate::types::TypeVariance::Invariant, |header| {
                        header.flags.variance()
                    })
            })
            .collect::<Vec<_>>();
        projected.type_parameters = crate::types::TypeParameters::new(
            parameter_names.clone(),
            parameter_bounds.clone(),
            parameter_variances,
        );
        projected.own_type_parameter_count = self
            .index
            .classifier_own_type_parameter_count(owner)
            .unwrap_or_default() as usize;

        let mut declarations = self
            .index
            .owned_declarations(owner)
            .iter()
            .filter_map(|declaration| {
                let anchor = self.index.declaration_anchor(*declaration)?;
                (anchor.kind == DeclarationKind::Constructor)
                    .then_some((anchor.sibling, *declaration))
            })
            .collect::<Vec<_>>();
        declarations.sort_unstable_by_key(|(sibling, _)| *sibling);
        projected.constructors.clear();
        projected
            .named_parameter_lists
            .retain(|parameters| parameters.annotation.is_some());
        let exposes_constructors = !flags.has(DeclarationFlags::INTERFACE)
            && !flags.has(DeclarationFlags::SINGLETON)
            && !flags.has(DeclarationFlags::ENUM);
        for (sibling, declaration) in declarations.into_iter().filter(|(_, declaration)| {
            exposes_constructors && !self.declaration_is_hidden_at_use(*declaration)
        }) {
            let Some(signature) = self.index.signature(declaration) else {
                continue;
            };
            let Some(callable) = self.index.callable_for_declaration(declaration) else {
                continue;
            };
            let parameters = signature
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect::<Vec<_>>();
            let (call_sig, reified) = self.callable_shape(callable.id, &parameters);
            let mut constructor = LibraryMember::new(
                "<init>".to_owned(),
                parameters.clone(),
                Ty::Unit,
                String::new(),
            );
            constructor.owner = Some(internal);
            constructor.call_sig = call_sig.clone();
            constructor.context_count = callable.shape.context_parameter_count as usize;
            constructor.reified = reified;
            let declared = self
                .index
                .declaration_header(declaration)
                .map_or(declaration_header.visibility, |header| header.visibility);
            constructor.visibility = declared.constructor_of(flags.has(DeclarationFlags::SEALED));
            constructor.annotations = self.index.declaration_annotations(declaration).to_vec();
            constructor.stable_declaration = Some(declaration);
            // The primary constructor is the classifier's first constructor sibling; secondary
            // constructors follow it in declaration order.
            constructor.set_is_primary_constructor(sibling == 0);
            if !parameter_names.is_empty() {
                let type_arguments = parameters_for_classifier(&parameter_names, &parameter_bounds);
                constructor.generic_sig = Some(GenericSig {
                    formals: parameter_names
                        .iter()
                        .map(crate::types::TyParamName::from)
                        .collect(),
                    formal_bounds: parameter_bounds.clone(),
                    receiver: None,
                    params: parameters.clone(),
                    ret: Ty::obj_args_name(internal, &type_arguments),
                    return_policy: GenericReturnPolicy::Exact,
                });
            }
            projected.named_parameter_lists.push(ParamList {
                visibility: constructor.visibility,
                names: call_sig.param_names.to_vec(),
                defaults: call_sig.param_defaults,
                types: parameters,
                recv_fun: call_sig.lambda_receiver_params,
                vararg: call_sig.vararg_index,
                annotation: None,
            });
            projected.constructors.push(constructor);
        }
        projected.inheritance.has_no_arg_constructor = projected
            .constructors
            .iter()
            .any(|constructor| constructor.call_sig.required == 0);

        let mut direct = self
            .index
            .owned_declarations(owner)
            .iter()
            .filter_map(|declaration| {
                let declaration = *declaration;
                let header = self.index.declaration_header(declaration)?;
                matches!(
                    header.kind,
                    DeclarationKind::Function | DeclarationKind::Property
                )
                .then_some((
                    self.index.source_order(declaration).unwrap_or(u32::MAX),
                    header.kind,
                    self.index.declaration_name(declaration)?.to_owned(),
                ))
            })
            .collect::<Vec<_>>();
        direct.sort_by_key(|(order, _, _)| *order);
        let mut direct_function_names = crate::fx_hash::HashSet::default();
        let mut direct_property_names = crate::fx_hash::HashSet::default();
        let mut ordered_names = Vec::new();
        for (_, kind, name) in direct {
            match kind {
                DeclarationKind::Function => {
                    direct_function_names.insert(name.clone());
                }
                DeclarationKind::Property => {
                    direct_property_names.insert(name.clone());
                }
                _ => unreachable!("direct callable inventory contains only functions/properties"),
            }
            if !ordered_names.contains(&name) {
                ordered_names.push(name);
            }
        }
        for name in &ordered_names {
            let (stable_functions, stable_members) = self.member_functions(
                owner,
                internal,
                flags.has(DeclarationFlags::INTERFACE),
                name,
            );
            let stable_properties = if direct_property_names.contains(name) {
                self.member_properties(
                    owner,
                    internal,
                    flags.has(DeclarationFlags::INTERFACE),
                    name,
                )
            } else {
                Default::default()
            };
            if stable_functions
                .iter()
                .any(|function| function.flags.deprecated_hidden)
                || stable_properties
                    .iter()
                    .any(|property| property.deprecated_hidden)
            {
                projected.hidden_deprecated_callables.insert(name.clone());
            }
            projected.members.extend(
                stable_members
                    .into_iter()
                    .filter(|member| !member.deprecated_hidden()),
            );
            let functions = FunctionSet {
                overloads: if direct_function_names.contains(name) {
                    stable_functions
                } else {
                    Default::default()
                },
            };
            let properties = PropertySet {
                overloads: stable_properties,
            };
            let callables = Callables::from_parts(functions, properties);
            if !matches!(callables, Callables::None) {
                projected.insert_declared_callables(name.clone(), callables);
            }
        }
        let projected = std::sync::Arc::new(projected);
        cache
            .classifiers
            .borrow_mut()
            .insert(owner, projected.clone());
        Some(projected)
    }

    /// Whether `declaration` is hidden at this provider view's use site. A common source binds to
    /// the `expect` header an `actual` (or one of its owned declarations) replaces, so the
    /// implementation's `HIDDEN` deprecation does not remove that candidate there.
    fn declaration_is_hidden_at_use(&self, declaration: DeclarationId) -> bool {
        self.declaration_is_deprecated_hidden(declaration)
            && !self.source_file.is_some_and(|source| {
                self.index
                    .binds_expectation(SourceFileId::from_raw(source), declaration)
            })
    }

    /// A hidden-deprecated declaration stays in emitted binary form and is absent from Kotlin
    /// candidate collection. Its provider published that meaning as an annotation fact.
    fn declaration_is_deprecated_hidden(&self, declaration: DeclarationId) -> bool {
        self.index
            .declaration_applied_annotations(declaration)
            .iter()
            .any(crate::types::ResolvedAnnotation::is_deprecated_hidden)
    }

    /// Availability of a source property's independently annotated accessors.
    fn property_accessor_availability(
        &self,
        declaration: DeclarationId,
    ) -> crate::libraries::PropertyAccessorAvailability {
        let available = |sibling| {
            self.index
                .owned_declaration(declaration, DeclarationKind::Accessor, sibling)
                .is_none_or(|accessor| !self.declaration_is_hidden_at_use(accessor))
        };
        crate::libraries::PropertyAccessorAvailability {
            getter: available(0),
            setter: available(1),
        }
    }

    fn semantic_callable(
        name: &str,
        parameters: Vec<Ty>,
        result: Ty,
        receiver: Option<Ty>,
        context_count: usize,
    ) -> LibraryCallable {
        let declared_params = Some(parameters.clone().into_boxed_slice());
        LibraryCallable {
            return_value_status: None,
            deprecation: None,
            external_identity: None,
            annotations: Vec::new().into(),
            annotation_applications: Vec::new().into(),
            signature_polymorphic: false,
            external_default_provider: None,
            external_property_identity: None,
            declaration_owner: None,
            owner: TypeName::ROOT,
            name: name.to_owned().into(),
            physical_name: None,
            reflection_name: Some(name.to_owned().into()),
            multifile_facade: None,
            compiler_intrinsic: None,
            semantic_role: None,
            property_accessor_role: None,
            overridden_declarations: Box::new([]),
            collection_barrier: None,
            inline_body_plan: None,
            plugin_expression: None,
            descriptor: String::new().into(),
            physical_params: parameters.clone().into(),
            physical_parameter_plan: Some(
                crate::libraries::physical_parameter_plan::source_parameter_plan(parameters.len()),
            ),
            params: parameters.into(),
            ret: result,
            physical_ret: result,
            suspend: false,
            is_abstract: false,
            visibility: crate::types::Visibility::Public,
            owner_is_interface: false,
            member_realization: MemberRealization::Dispatch,
            inline: InlineKind::None,
            default_call: false,
            defaults_from_declaration: false,
            transformed_entry_tail: None,
            vararg_elem: None,
            vararg_index: None,
            signature: None,
            origin: Origin::Module {
                facade: TypeName::ROOT,
            },
            source_receiver: receiver,
            declared_params,
            inline_modifiers: Box::new([]),
            reified_type_parameter_ordinals: Box::new([]),
            context_count,
            contract: None,
            equality_bound: None,
            generic_sig: None,
            singleton_dispatch: None,
            default_realization: None,
            nonvirtual_realization: None,
            overridden_call_realizations: Box::new([]),
            declared_ret: None,
            result_alias: None,
            overridden_results: Box::new([]),
            enhanced_result: crate::libraries::EnhancedResult::NONE,
        }
    }

    /// Preserve declaration existence while checking an already-invalid module. The unresolved
    /// type is created only in this transient provider projection; it is never stored in the
    /// resolved index and an invalid module never reaches FIR, lowering, metadata, or a backend.
    fn failed_property_projection(
        &self,
        declaration: DeclarationId,
        name: &str,
        kind: PropKind,
        owner: TypeName,
        shape: PropertyProjectionShape,
    ) -> PropertyInfo {
        let PropertyProjectionShape {
            receiver,
            context_count,
            owner_is_annotation,
        } = shape;
        let header = self
            .index
            .declaration_header(declaration)
            .expect("a failed property projection requires its stable declaration header");
        // Mutability is part of the declaration's stable header, available before its signature.
        let mutable = header.flags.has(DeclarationFlags::MUTABLE);
        let mut parameters = vec![Ty::Error; context_count];
        if receiver.is_some() {
            parameters.insert(context_count, Ty::Error);
        }
        let mut getter = Self::semantic_callable(
            &projected_getter_name(name, owner_is_annotation),
            parameters.clone(),
            Ty::Error,
            receiver,
            context_count,
        );
        getter.owner = owner;
        let setter = mutable.then(|| {
            parameters.push(Ty::Error);
            let mut setter = Self::semantic_callable(
                &crate::names::property_setter_name(name),
                parameters,
                Ty::Unit,
                receiver,
                context_count,
            );
            setter.owner = owner;
            setter
        });
        let setter_visibility = self
            .index
            .owned_declaration(declaration, DeclarationKind::Accessor, 1)
            .and_then(|setter| self.index.declaration_header(setter))
            .map_or(header.visibility, |setter| setter.visibility);
        PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: name.to_owned(),
            kind,
            receiver,
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            ty: Ty::Error,
            context_count,
            context_param_names: self.property_context_parameter_names(declaration, context_count),
            context_parameter_identities: self
                .property_context_parameter_identities(declaration, context_count),
            getter,
            setter: setter.map(Box::new),
            setter_visibility,
            setter_parameter_name: self.property_setter_parameter_name(declaration, context_count),
            is_const: header.flags.has(DeclarationFlags::CONST),
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: self.declaration_is_hidden_at_use(declaration),
            accessor_availability: self.property_accessor_availability(declaration),
            is_final: header.flags.has(DeclarationFlags::FINAL),
            visibility: header.visibility,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: Some(declaration),
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            producer: crate::libraries::PropertyProducer::KotlinAccessor,
            read_stability: crate::libraries::PropertyReadStability::Unstable,
        }
    }

    /// Preserve a failed callable's declaration and source arity during diagnostic recovery. As
    /// with [`Self::failed_property_projection`], `Ty::Error` exists only in this transient symbol
    /// view of an already-invalid module; no failed signature is inserted into the finalized index
    /// or allowed to reach checked FIR and lowering.
    fn failed_function_projection(
        &self,
        declaration: DeclarationId,
        name: &str,
        kind: FnKind,
        owner: TypeName,
        receiver: Option<Ty>,
        owner_is_interface: bool,
    ) -> Option<FunctionInfo> {
        let header = self.index.declaration_header(declaration)?;
        let callable_header = self.index.callable_for_declaration(declaration)?;
        let parameter_count = self.index.callable_parameter_name_count(callable_header.id);
        let parameters = vec![Ty::Error; parameter_count];
        let context_count = callable_header.shape.context_parameter_count as usize;
        if context_count > parameters.len() {
            return None;
        }
        let (call_sig, reified) = self.callable_shape(callable_header.id, &parameters);
        let mut realized_parameters = parameters.clone();
        if let Some(receiver) = receiver {
            realized_parameters.insert(context_count, receiver);
        }
        let mut callable = Self::semantic_callable(
            name,
            realized_parameters,
            Ty::Error,
            receiver,
            context_count,
        );
        callable.owner = owner;
        callable.origin = Origin::Module { facade: owner };
        callable.owner_is_interface = owner_is_interface;
        callable.suspend = header.flags.has(DeclarationFlags::SUSPEND);
        callable.is_abstract = header.flags.has(DeclarationFlags::ABSTRACT);

        let mut function = FunctionInfo::plain(kind, receiver, callable);
        function.flags = FnFlags {
            inline: InlineKind::None,
            reified,
            suspend: header.flags.has(DeclarationFlags::SUSPEND),
            operator: header.flags.has(DeclarationFlags::OPERATOR),
            infix: header.flags.has(DeclarationFlags::INFIX),
            is_abstract: header.flags.has(DeclarationFlags::ABSTRACT),
            is_final: header.flags.has(DeclarationFlags::FINAL),
            deprecated_hidden: false,
            inherited_by_delegation: false,
            signature_polymorphic: false,
            return_value_status: None,
            hidden_renamed: false,
            realizes_kotlin_property: false,
        };
        function.visibility = header.visibility;
        function.overload_rank = self.index.source_order(declaration).unwrap_or(u32::MAX);
        function.call_sig = call_sig;
        function.call_sig.only_input_type_formals = self.only_input_type_formals(declaration);
        function.default_values = vec![None; parameter_count];
        function.context_count = context_count;
        function.source_file = self
            .index
            .declaration_anchor(declaration)
            .map(|anchor| anchor.source.raw());
        function.stable_declaration = Some(declaration);
        Some(function)
    }

    /// The declaration's type parameters written `@kotlin.internal.OnlyInputTypes`, as the call policy
    /// every provider exposes.
    fn only_input_type_formals(&self, declaration: DeclarationId) -> Vec<String> {
        (0..)
            .map_while(|ordinal| self.index.type_parameter(declaration, ordinal))
            .filter(|&parameter| {
                self.index
                    .type_parameter_header(parameter)
                    .is_some_and(|header| header.flags.is_only_input_types())
            })
            .filter_map(|parameter| self.index.type_parameter_semantic_name(parameter))
            .map(str::to_owned)
            .collect()
    }

    fn declaration_formals(
        &self,
        declaration: DeclarationId,
    ) -> (Vec<crate::types::TyParamName>, Vec<Vec<Ty>>) {
        let mut formals = Vec::new();
        let mut bounds = Vec::new();
        for ordinal in 0.. {
            let Some(parameter) = self.index.type_parameter(declaration, ordinal) else {
                break;
            };
            let Some(header) = self.index.type_parameter_header(parameter) else {
                break;
            };
            formals.push(crate::types::TyParamName::new(
                self.index
                    .type_parameter_semantic_name(parameter)
                    .unwrap_or(""),
            ));
            bounds.push(header.bounds.iter().map(|bound| bound.ty.get()).collect());
        }
        (formals, bounds)
    }

    fn callable_shape(&self, callable: super::CallableId, parameters: &[Ty]) -> (CallSig, bool) {
        let mut names = Vec::with_capacity(parameters.len());
        let mut defaults = Vec::with_capacity(parameters.len());
        let mut exact = Vec::with_capacity(parameters.len());
        let mut no_infer = Vec::with_capacity(parameters.len());
        let mut implicit_integer_coercion = Vec::with_capacity(parameters.len());
        let mut inline_modifiers = Vec::with_capacity(parameters.len());
        let mut vararg_index = None;
        for ordinal in 0..parameters.len() {
            let ordinal_u32 = u32::try_from(ordinal).expect("too many callable parameters");
            let Some(parameter) = self.index.callable_parameter(callable, ordinal_u32) else {
                names.push("_".to_owned());
                defaults.push(false);
                exact.push(false);
                no_infer.push(false);
                implicit_integer_coercion.push(false);
                inline_modifiers.push(crate::types::InlineParameterModifier::None);
                continue;
            };
            names.push(
                self.index
                    .callable_parameter_name(callable, ordinal_u32)
                    .unwrap_or("_")
                    .to_owned(),
            );
            let flags = parameter.flags();
            defaults.push(flags.has_default());
            exact.push(flags.is_exact());
            no_infer.push(flags.is_no_infer());
            implicit_integer_coercion.push(flags.has_implicit_integer_coercion());
            inline_modifiers.push(flags.inline_modifier());
            if flags.is_vararg() {
                vararg_index = Some(ordinal);
            }
        }
        let trailing_defaults = if vararg_index.is_some() {
            0
        } else {
            defaults
                .iter()
                .rev()
                .take_while(|default| **default)
                .count()
        };
        let lambda_param_types = parameters
            .iter()
            .map(|parameter| match parameter.non_null().kind() {
                TyKind::Fun(signature) => signature.params.clone(),
                _ => Vec::new(),
            })
            .collect::<Vec<_>>();
        let lambda_receivers = parameters
            .iter()
            .map(|parameter| {
                matches!(parameter.non_null().kind(), TyKind::Fun(signature) if signature.has_receiver)
            })
            .collect::<Vec<_>>();
        let lambda_context_counts = parameters
            .iter()
            .map(|parameter| match parameter.non_null().kind() {
                TyKind::Fun(signature) => signature.context_count,
                _ => 0,
            })
            .collect::<Vec<_>>();
        let mut shape = CallSig::source(
            names,
            defaults,
            lambda_param_types,
            lambda_receivers,
            lambda_context_counts,
            parameters.len().saturating_sub(trailing_defaults),
            vararg_index,
        );
        shape.parameter_identities = (0..parameters.len())
            .map(|ordinal| {
                self.index
                    .callable_parameter_identity(callable, ordinal as u32)
                    .expect("a projected callable retains every typed parameter identity")
            })
            .collect();
        shape.exact_params = exact.into();
        shape.no_infer_params = no_infer.into();
        shape.implicit_integer_coercion = implicit_integer_coercion.into();
        shape.inline_modifiers = inline_modifiers;
        let reified_type_parameter_ordinals = self
            .index
            .callable(callable)
            .into_iter()
            .flat_map(|callable| {
                (0..)
                    .map_while(move |ordinal| {
                        self.index
                            .type_parameter(callable.declaration, ordinal)
                            .map(|parameter| (ordinal, parameter))
                    })
                    .filter_map(|(ordinal, parameter)| {
                        self.index
                            .type_parameter_header(parameter)?
                            .flags
                            .is_reified()
                            .then_some(ordinal)
                    })
            })
            .collect::<Vec<_>>();
        let reified = !reified_type_parameter_ordinals.is_empty();
        shape.reified_type_parameter_ordinals = reified_type_parameter_ordinals;
        (shape, reified)
    }

    /// Project direct source methods of one classifier from the finalized index. The returned
    /// `FunctionInfo` is the ordinary resolver surface; `LibraryMember` is the equivalent direct
    /// classifier surface used by hierarchy/capability queries. Both are built from the same stable
    /// declaration so they cannot disagree after the legacy `ClassSig` is released.
    fn member_functions(
        &self,
        owner: DeclarationId,
        internal: TypeName,
        is_interface: bool,
        name: &str,
    ) -> (Vec<FunctionInfo>, Vec<LibraryMember>) {
        let mut functions = Vec::new();
        let mut members = Vec::new();
        // Both tables answer; walk the shorter one. A common spelling (`toString`, `get`) is
        // declared module-wide, an owner declares a bounded member list.
        let named = self.index.declarations_named(name);
        let owned = self.index.owned_declarations(owner);
        let candidates = if owned.len() < named.len() {
            owned
        } else {
            named
        };
        for &declaration in candidates {
            let Some(header) = self.index.declaration_header(declaration) else {
                continue;
            };
            if header.kind != DeclarationKind::Function
                || header.owner != Some(owner)
                || self.index.declaration_name(declaration) != Some(name)
            {
                continue;
            }
            let deprecated_hidden = self.declaration_is_hidden_at_use(declaration);
            // Kotlin members are final by default. An override stays open unless it writes
            // `final`; interface declarations are likewise overridable without an `open` token.
            let is_final = member_property_is_final(header.flags, is_interface);
            let Some(callable_header) = self.index.callable_for_declaration(declaration) else {
                continue;
            };
            let Some(signature) = self.index.signature(declaration) else {
                if let Some(mut function) = self.failed_function_projection(
                    declaration,
                    name,
                    if callable_header.shape.extension_receiver.is_some() {
                        FnKind::Extension
                    } else {
                        FnKind::Member
                    },
                    internal,
                    callable_header
                        .shape
                        .extension_receiver
                        .map(|receiver| receiver.get()),
                    is_interface,
                ) {
                    function.flags.is_final = is_final;
                    function.flags.deprecated_hidden = deprecated_hidden;
                    functions.push(function);
                }
                continue;
            };
            let parameters = signature
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect::<Vec<_>>();
            let result = signature.result.get();
            let context_count = callable_header.shape.context_parameter_count as usize;
            if context_count > parameters.len() {
                continue;
            }
            let receiver = callable_header
                .shape
                .extension_receiver
                .map(|receiver| receiver.get());
            let (call_sig, reified) = self.callable_shape(callable_header.id, &parameters);
            let behavior = self.index.callable_behavior(callable_header.id);
            let (formals, formal_bounds) = self.declaration_formals(declaration);
            let generic_sig = (!formals.is_empty()
                || receiver.is_some_and(Ty::mentions_ty_param)
                || parameters.iter().copied().any(Ty::mentions_ty_param)
                || result.mentions_ty_param())
            .then(|| GenericSig {
                formals,
                formal_bounds,
                receiver,
                params: parameters.clone(),
                ret: result,
                return_policy: GenericReturnPolicy::Exact,
            });

            let mut realized_parameters = parameters.clone();
            if let Some(receiver) = receiver {
                realized_parameters.insert(context_count, receiver);
            }
            let mut callable = Self::semantic_callable(
                name,
                realized_parameters.clone(),
                result,
                receiver,
                context_count,
            );
            callable.owner = internal;
            callable.origin = Origin::Module { facade: internal };
            callable.owner_is_interface = is_interface;
            callable.suspend = header.flags.has(DeclarationFlags::SUSPEND);
            callable.is_abstract = header.flags.has(DeclarationFlags::ABSTRACT);
            callable.inline =
                InlineKind::from_flags(callable_header.is_inline(), behavior.requires_splice);
            callable.plugin_expression = behavior.plugin_expression;
            callable.contract = self
                .index
                .contract(declaration)
                .map(|contract| contract.to_arc());
            callable.equality_bound = self
                .index
                .callable_equality_bound(callable_header.id)
                .map(|bound| bound.get());
            callable.generic_sig = generic_sig.clone().map(Into::into);
            callable.result_alias = signature.result_alias();

            let mut function = FunctionInfo::plain(
                if receiver.is_some() {
                    FnKind::Extension
                } else {
                    FnKind::Member
                },
                receiver,
                callable,
            );
            function.flags = FnFlags {
                inline: InlineKind::from_flags(
                    callable_header.is_inline(),
                    behavior.requires_splice,
                ),
                reified,
                suspend: header.flags.has(DeclarationFlags::SUSPEND),
                operator: header.flags.has(DeclarationFlags::OPERATOR),
                infix: header.flags.has(DeclarationFlags::INFIX),
                is_abstract: header.flags.has(DeclarationFlags::ABSTRACT),
                is_final,
                deprecated_hidden,
                inherited_by_delegation: false,
                signature_polymorphic: false,
                return_value_status: None,
                hidden_renamed: false,
                realizes_kotlin_property: false,
            };
            function.visibility = header.visibility;
            function.overload_rank = self.index.source_order(declaration).unwrap_or(u32::MAX);
            function.generic_sig = generic_sig.clone();
            function.projected_return_hazard = behavior.projected_return_hazard;
            function.call_sig = call_sig.clone();
            function.call_sig.only_input_type_formals = self.only_input_type_formals(declaration);
            function.default_values = vec![None; parameters.len()];
            function.context_count = context_count;
            function.source_file = self
                .index
                .declaration_anchor(declaration)
                .map(|anchor| anchor.source.raw());
            function.stable_declaration = Some(declaration);
            function.callable.annotations = self
                .index
                .declaration_annotations(declaration)
                .to_vec()
                .into();
            functions.push(function);

            let mut member =
                LibraryMember::new(name.to_owned(), realized_parameters, result, String::new());
            member.owner = Some(internal);
            member.generic_sig = generic_sig;
            member.result_alias = signature.result_alias();
            member.set_is_interface(is_interface);
            member.set_is_abstract(header.flags.has(DeclarationFlags::ABSTRACT));
            member.set_is_final(is_final);
            member.set_deprecated_hidden(deprecated_hidden);
            member.set_suspend(header.flags.has(DeclarationFlags::SUSPEND));
            member.set_is_operator(header.flags.has(DeclarationFlags::OPERATOR));
            member.set_is_infix(header.flags.has(DeclarationFlags::INFIX));
            member.set_is_member_extension(receiver.is_some());
            member.inline =
                InlineKind::from_flags(callable_header.is_inline(), behavior.requires_splice);
            member.reified = reified;
            member.visibility = header.visibility;
            member.call_sig = call_sig;
            member.context_count = context_count;
            member.annotations = self.index.declaration_annotations(declaration).to_vec();
            member.contract = self
                .index
                .contract(declaration)
                .map(|contract| contract.to_arc());
            member.equality_bound = self
                .index
                .callable_equality_bound(callable_header.id)
                .map(|bound| bound.get());
            member.default_values = vec![None; parameters.len()];
            member.plugin_expression = behavior.plugin_expression;
            member.stable_declaration = Some(declaration);
            members.push(member);
        }
        functions.sort_by_key(|function| function.overload_rank);
        members.sort_by_key(|member| {
            member
                .stable_declaration
                .and_then(|declaration| self.index.source_order(declaration))
                .unwrap_or(u32::MAX)
        });
        (functions, members)
    }

    /// Project one source function by stable declaration identity. Enum-entry subclasses have no
    /// source classifier declaration of their own, so their methods are not reachable through an
    /// ordinary classifier member lookup; Pass 2 still needs the exact finalized callable shape
    /// when constructing that entry's lexical body scope.
    pub(crate) fn function_for_declaration(
        &self,
        declaration: DeclarationId,
        owner_internal: TypeName,
        owner_is_interface: bool,
    ) -> Option<FunctionInfo> {
        let header = self.index.declaration_header(declaration)?;
        let owner = header.owner?;
        let name = self.index.declaration_name(declaration)?;
        self.member_functions(owner, owner_internal, owner_is_interface, name)
            .0
            .into_iter()
            .find(|function| function.stable_declaration == Some(declaration))
    }

    fn member_properties(
        &self,
        owner: DeclarationId,
        internal: TypeName,
        is_interface: bool,
        name: &str,
    ) -> Vec<PropertyInfo> {
        let mut properties = Vec::new();
        let owner_is_annotation = self
            .index
            .declaration_header(owner)
            .is_some_and(|header| header.flags.has(DeclarationFlags::ANNOTATION_CLASS));
        // Both tables answer; walk the shorter one. A common spelling (`value`, `name`) is
        // declared module-wide, an owner declares a bounded member list.
        let named = self.index.declarations_named(name);
        let owned = self.index.owned_declarations(owner);
        let candidates = if owned.len() < named.len() {
            owned
        } else {
            named
        };
        for &declaration in candidates {
            let Some(header) = self.index.declaration_header(declaration) else {
                continue;
            };
            if header.kind != DeclarationKind::Property
                || header.owner != Some(owner)
                || self.index.declaration_name(declaration) != Some(name)
            {
                continue;
            }
            let property = self
                .index
                .property_for_declaration(declaration)
                .and_then(|property| self.index.property(property));
            let Some(signature) = self.index.signature(declaration) else {
                let receiver = property
                    .and_then(|property| property.extension_receiver)
                    .map(|receiver| receiver.get());
                properties.push(
                    self.failed_property_projection(
                        declaration,
                        name,
                        if receiver.is_some() {
                            PropKind::MemberExtension
                        } else {
                            PropKind::Member
                        },
                        internal,
                        PropertyProjectionShape {
                            receiver,
                            context_count: property
                                .map_or(0, |property| property.context_parameter_count as usize),
                            owner_is_annotation,
                        },
                    ),
                );
                continue;
            };
            let Some(property) = property else {
                continue;
            };
            let context_count = property.context_parameter_count as usize;
            if context_count > signature.parameters.len() {
                continue;
            }
            let context_parameters = signature.parameters[..context_count]
                .iter()
                .map(|parameter| parameter.get())
                .collect::<Vec<_>>();
            let receiver = property.extension_receiver.map(|receiver| receiver.get());
            let public_ty = signature.result.get();
            let (formals, formal_bounds) = self.declaration_formals(declaration);

            let mut getter_parameters = context_parameters.clone();
            if let Some(receiver) = receiver {
                getter_parameters.insert(context_count, receiver);
            }
            let mut getter = Self::semantic_callable(
                &projected_getter_name(name, owner_is_annotation),
                getter_parameters.clone(),
                public_ty,
                receiver,
                context_count,
            );
            getter.owner = internal;
            getter.origin = Origin::Module { facade: internal };
            getter.owner_is_interface = is_interface;
            getter.is_abstract = header.flags.has(DeclarationFlags::ABSTRACT);
            getter.result_alias = signature.result_alias();
            let mut setter = property.mutable.then(|| {
                let mut parameters = getter_parameters.clone();
                parameters.push(stored_value_ty(public_ty));
                let setter_name = crate::names::property_setter_name(name);
                let mut setter = Self::semantic_callable(
                    &setter_name,
                    parameters,
                    Ty::Unit,
                    receiver,
                    context_count,
                );
                setter.owner = internal;
                setter.origin = Origin::Module { facade: internal };
                setter.owner_is_interface = is_interface;
                setter.is_abstract = header.flags.has(DeclarationFlags::ABSTRACT);
                setter
            });
            if !formals.is_empty()
                || receiver.is_some_and(Ty::mentions_ty_param)
                || context_parameters
                    .iter()
                    .copied()
                    .any(Ty::mentions_ty_param)
                || public_ty.mentions_ty_param()
            {
                let generic = GenericSig {
                    formals: formals.clone(),
                    formal_bounds,
                    receiver,
                    params: context_parameters.clone(),
                    ret: public_ty,
                    return_policy: GenericReturnPolicy::Exact,
                };
                getter.generic_sig = Some(crate::shared::Shared::from(generic.clone()));
                if let Some(setter) = &mut setter {
                    let mut setter_generic = generic;
                    setter_generic.params.push(public_ty);
                    setter_generic.ret = Ty::Unit;
                    setter.generic_sig = Some(crate::shared::Shared::from(setter_generic));
                }
            }
            let setter_visibility = self
                .index
                .owned_declaration(declaration, DeclarationKind::Accessor, 1)
                .and_then(|setter| self.index.declaration_header(setter))
                .map_or(header.visibility, |setter| setter.visibility);
            let is_final = member_property_is_final(header.flags, is_interface);
            properties.push(PropertyInfo {
                stores_backing_field: crate::fir::property_stores_field(
                    DeclarationFlags::default().with(DeclarationFlags::INTERFACE, is_interface),
                    header.flags,
                ),
                return_value_status: None,
                name: name.to_owned(),
                kind: if receiver.is_some() {
                    PropKind::MemberExtension
                } else {
                    PropKind::Member
                },
                receiver,
                associated_classifier: None,
                associated_access_owner: None,
                companion_associated: false,
                formals,
                // Property lookup exposes the declared Kotlin type. A narrower explicit backing
                // field is storage visible only while checking the declaring body's lexical
                // `field`/own-property access and is already published separately on PropertyHeader.
                ty: public_ty,
                context_count,
                context_param_names: self
                    .property_context_parameter_names(declaration, context_count),
                context_parameter_identities: self
                    .property_context_parameter_identities(declaration, context_count),
                getter,
                setter: setter.map(Box::new),
                setter_visibility,
                setter_parameter_name: self
                    .property_setter_parameter_name(declaration, context_count),
                is_const: header.flags.has(DeclarationFlags::CONST),
                implicit_integer_coercion: false,
                compile_time_constant: self.index.compile_time_constant(declaration).cloned(),
                metadata_constant_read: false,
                deprecated_hidden: self.declaration_is_hidden_at_use(declaration),
                accessor_availability: self.property_accessor_availability(declaration),
                is_final,
                visibility: header.visibility,
                owner: internal,
                receiver_rank: 0,
                source_key: None,
                stable_declaration: Some(declaration),
                source_visible: property.source_visible,
                getter_declaration: None,
                setter_declaration: None,
                source_member: None,
                producer: crate::libraries::PropertyProducer::KotlinAccessor,
                read_stability: property_read_stability(
                    header.flags,
                    !is_final,
                    context_count != 0,
                ),
            });
        }
        properties.sort_by_key(|property| {
            property
                .stable_declaration
                .and_then(|declaration| self.index.source_order(declaration))
                .unwrap_or(u32::MAX)
        });
        properties
    }

    fn companion_classifier(&self, owner: DeclarationId) -> Option<(DeclarationId, TypeName)> {
        let declaration = self.index.companion_declaration(owner)?;
        self.index
            .classifier_header(declaration)
            .map(|classifier| (declaration, classifier.classifier))
    }

    /// Project declarations accessed through a classifier value (`Limits.MAX`, `C.make()`) from
    /// the stable companion classifier. The declaration remains owned by the companion and carries
    /// an explicit singleton dispatch; the outer classifier is only the source lookup namespace.
    fn associated_companion_callables(
        &self,
        owner: TypeName,
        name: &str,
    ) -> (Vec<FunctionInfo>, Vec<PropertyInfo>) {
        let Some(owner_declaration) = self.index.classifier_in_source(owner, self.source_file)
        else {
            return (Vec::new(), Vec::new());
        };
        let Some((companion_declaration, companion)) = self.companion_classifier(owner_declaration)
        else {
            return (Vec::new(), Vec::new());
        };
        let singleton = crate::libraries::SingletonDispatch {
            classifier: companion,
        };
        let (mut functions, _) =
            self.member_functions(companion_declaration, companion, false, name);
        for function in &mut functions {
            if function.kind == FnKind::Member {
                function.kind = FnKind::TopLevel;
                function.receiver = None;
            }
            function.callable.singleton_dispatch = Some(Box::new(singleton));
        }
        let mut properties = self.member_properties(companion_declaration, companion, false, name);
        for property in &mut properties {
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
        }
        (functions, properties)
    }

    fn top_level_functions(&self, namespace: SymbolNamespace, name: &str) -> Vec<FunctionInfo> {
        let mut functions = Vec::new();
        for &declaration in self.index.top_level_declarations_named(name) {
            let Some(header) = self.index.declaration_header(declaration) else {
                continue;
            };
            if header.kind != DeclarationKind::Function || header.owner.is_some() {
                continue;
            }
            let Some(anchor) = self.index.declaration_anchor(declaration) else {
                continue;
            };
            // A refined common fragment sees only its own declarations and those of the fragments
            // it refines: the platform declarations that refine it are no candidates there.
            if !self.index.source_sees(
                self.source_file,
                Some(anchor.source.raw()),
                Some(declaration),
            ) {
                continue;
            }
            let declaration_package = self
                .index
                .source_package(anchor.source)
                .unwrap_or(TypeName::ROOT);
            let Some(callable_header) = self.index.callable_for_declaration(declaration) else {
                continue;
            };
            // A companion-associated declaration is never an extension of a value of its
            // classifier: its declared receiver names the classifier and is not a value parameter.
            let declared_receiver = self.index.callable_receiver(callable_header);
            let Some(associated_classifier) = associated_classifier(
                header.flags,
                declared_receiver,
                namespace,
                declaration_package,
            ) else {
                continue;
            };
            let receiver = declared_receiver
                .and_then(DeclaredReceiver::value)
                .map(ResolvedTy::get);
            let kind = if receiver.is_some() {
                FnKind::Extension
            } else {
                FnKind::TopLevel
            };
            let Some(signature) = self.index.signature(declaration) else {
                if let Some(mut function) = self.failed_function_projection(
                    declaration,
                    name,
                    kind,
                    TypeName::ROOT,
                    receiver,
                    false,
                ) {
                    function.associated_classifier = associated_classifier;
                    function.associated_access_owner = associated_classifier
                        .filter(|_| header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER));
                    functions.push(function);
                }
                continue;
            };
            let parameters = signature
                .parameters
                .iter()
                .map(|parameter| parameter.get())
                .collect::<Vec<_>>();
            let result = signature.result.get();
            let context_count = callable_header.shape.context_parameter_count as usize;
            if context_count > parameters.len() {
                continue;
            }
            let (call_sig, reified) = self.callable_shape(callable_header.id, &parameters);
            let behavior = self.index.callable_behavior(callable_header.id);
            let (formals, formal_bounds) = self.declaration_formals(declaration);
            let generic_sig = (!formals.is_empty()).then(|| GenericSig {
                formals,
                formal_bounds,
                receiver,
                params: parameters.clone(),
                ret: result,
                return_policy: GenericReturnPolicy::Exact,
            });
            let mut realized_parameters = parameters.clone();
            if let Some(receiver) = receiver {
                realized_parameters.insert(context_count.min(realized_parameters.len()), receiver);
            }
            let mut callable =
                Self::semantic_callable(name, realized_parameters, result, receiver, context_count);
            if associated_classifier.is_none() {
                callable.declaration_owner = Some(crate::types::SemanticCallableOwner::Package(
                    declaration_package,
                ));
            }
            callable.suspend = header.flags.has(DeclarationFlags::SUSPEND);
            callable.is_abstract = header.flags.has(DeclarationFlags::ABSTRACT);
            callable.inline =
                InlineKind::from_flags(callable_header.is_inline(), behavior.requires_splice);
            callable.plugin_expression = behavior.plugin_expression;
            callable.contract = self
                .index
                .contract(declaration)
                .map(|contract| contract.to_arc());
            callable.equality_bound = self
                .index
                .callable_equality_bound(callable_header.id)
                .map(|bound| bound.get());
            callable.generic_sig = generic_sig.clone().map(Into::into);
            let any = Ty::obj("kotlin/Any");
            let receiver_rank = if receiver.is_some_and(|receiver| {
                receiver.non_null().is_ty_param() || receiver.non_null() == any
            }) {
                1
            } else {
                0
            };
            let mut function = FunctionInfo::plain(kind, receiver, callable);
            function.associated_classifier = associated_classifier;
            function.associated_access_owner = associated_classifier
                .filter(|_| header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER));
            function.flags = FnFlags {
                inline: InlineKind::from_flags(
                    callable_header.is_inline(),
                    behavior.requires_splice,
                ),
                reified,
                suspend: header.flags.has(DeclarationFlags::SUSPEND),
                operator: header.flags.has(DeclarationFlags::OPERATOR),
                infix: header.flags.has(DeclarationFlags::INFIX),
                is_abstract: header.flags.has(DeclarationFlags::ABSTRACT),
                is_final: header.flags.has(DeclarationFlags::FINAL),
                deprecated_hidden: self.declaration_is_hidden_at_use(declaration),
                inherited_by_delegation: false,
                signature_polymorphic: false,
                return_value_status: None,
                hidden_renamed: false,
                realizes_kotlin_property: false,
            };
            function.visibility = header.visibility;
            function.receiver_rank = receiver_rank;
            function.overload_rank = self.index.source_order(declaration).unwrap_or(u32::MAX);
            function.generic_sig = generic_sig;
            function.projected_return_hazard = behavior.projected_return_hazard;
            function.call_sig = call_sig;
            function.call_sig.only_input_type_formals = self.only_input_type_formals(declaration);
            function.default_values = vec![None; parameters.len()];
            function.context_count = context_count;
            function.source_file = Some(anchor.source.raw());
            function.stable_declaration = Some(declaration);
            function.callable.annotations = self
                .index
                .declaration_annotations(declaration)
                .to_vec()
                .into();
            functions.push(function);
        }
        functions.sort_by_key(|function| function.overload_rank);
        functions
    }

    fn top_level_properties(&self, namespace: SymbolNamespace, name: &str) -> Vec<PropertyInfo> {
        let mut properties = Vec::new();
        for &declaration in self.index.top_level_declarations_named(name) {
            let Some(header) = self.index.declaration_header(declaration) else {
                continue;
            };
            if header.kind != DeclarationKind::Property || header.owner.is_some() {
                continue;
            }
            let Some(anchor) = self.index.declaration_anchor(declaration) else {
                continue;
            };
            // A refined common fragment sees only its own declarations and those of the fragments
            // it refines: the platform declarations that refine it are no candidates there.
            if !self.index.source_sees(
                self.source_file,
                Some(anchor.source.raw()),
                Some(declaration),
            ) {
                continue;
            }
            let declaration_package = self
                .index
                .source_package(anchor.source)
                .unwrap_or(TypeName::ROOT);
            let property = self
                .index
                .property_for_declaration(declaration)
                .and_then(|property| self.index.property(property));
            // A companion-associated property takes no classifier parameter; see
            // `associated_classifier` for where each kind is published.
            let declared_receiver =
                property.and_then(|property| self.index.property_receiver(property));
            let Some(associated_classifier) = associated_classifier(
                header.flags,
                declared_receiver,
                namespace,
                declaration_package,
            ) else {
                continue;
            };
            let receiver = declared_receiver
                .and_then(DeclaredReceiver::value)
                .map(ResolvedTy::get);
            if header.visibility.is_private() && self.source_file != Some(anchor.source.raw()) {
                continue;
            }
            let kind = if receiver.is_some() {
                PropKind::Extension
            } else {
                PropKind::TopLevel
            };
            let Some(signature) = self.index.signature(declaration) else {
                let mut failed = self.failed_property_projection(
                    declaration,
                    name,
                    kind,
                    TypeName::ROOT,
                    PropertyProjectionShape {
                        receiver,
                        context_count: property
                            .map_or(0, |property| property.context_parameter_count as usize),
                        owner_is_annotation: false,
                    },
                );
                failed.associated_classifier = associated_classifier;
                failed.companion_associated = associated_classifier.is_some();
                if header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER) {
                    failed.associated_access_owner = associated_classifier;
                }
                properties.push(failed);
                continue;
            };
            let Some(property) = property else {
                continue;
            };
            let context_count = property.context_parameter_count as usize;
            if context_count > signature.parameters.len() {
                continue;
            }
            let context_parameters = signature.parameters[..context_count]
                .iter()
                .map(|parameter| parameter.get())
                .collect::<Vec<_>>();
            let public_ty = signature.result.get();
            let read_ty = (receiver.is_none() && self.source_file == Some(anchor.source.raw()))
                .then(|| property.storage_type.map(|storage| storage.get()))
                .flatten()
                .unwrap_or(public_ty);
            let (formals, formal_bounds) = self.declaration_formals(declaration);

            // Normalize the declaration into the same accessor-shaped candidate that dependency
            // providers publish. Selection carries this spelling with the stable PropertyId; a
            // backend may realize target-specific mangling, but must not rebuild `get`/`set` from
            // the property spelling after selection.
            let mut getter_parameters = context_parameters.clone();
            if let Some(receiver) = receiver {
                getter_parameters.insert(context_count, receiver);
            }
            let getter_name = crate::names::property_getter_name(name);
            let mut getter = Self::semantic_callable(
                &getter_name,
                getter_parameters.clone(),
                public_ty,
                receiver,
                context_count,
            );
            if associated_classifier.is_none() {
                getter.declaration_owner = Some(crate::types::SemanticCallableOwner::Package(
                    declaration_package,
                ));
            }
            getter.result_alias = signature.result_alias();
            let mut setter = property.mutable.then(|| {
                let mut parameters = getter_parameters.clone();
                parameters.push(stored_value_ty(public_ty));
                let setter_name = crate::names::property_setter_name(name);
                let mut setter = Self::semantic_callable(
                    &setter_name,
                    parameters,
                    Ty::Unit,
                    receiver,
                    context_count,
                );
                setter.declaration_owner = getter.declaration_owner;
                setter
            });
            if !formals.is_empty() {
                let generic = GenericSig {
                    formals: formals.clone(),
                    formal_bounds,
                    receiver,
                    params: context_parameters.clone(),
                    ret: public_ty,
                    return_policy: GenericReturnPolicy::Exact,
                };
                getter.generic_sig = Some(crate::shared::Shared::from(generic.clone()));
                if let Some(setter) = &mut setter {
                    let mut setter_generic = generic;
                    setter_generic.params.push(public_ty);
                    setter_generic.ret = Ty::Unit;
                    setter.generic_sig = Some(crate::shared::Shared::from(setter_generic));
                }
            }
            let setter_visibility = self
                .index
                .owned_declaration(declaration, DeclarationKind::Accessor, 1)
                .and_then(|setter| self.index.declaration_header(setter))
                .map_or(header.visibility, |setter| setter.visibility);
            properties.push(PropertyInfo {
                stores_backing_field: false,
                return_value_status: None,
                name: name.to_owned(),
                kind,
                receiver,
                associated_classifier,
                associated_access_owner: associated_classifier
                    .filter(|_| header.flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER)),
                companion_associated: associated_classifier.is_some(),
                formals,
                ty: read_ty,
                context_count,
                context_param_names: self
                    .property_context_parameter_names(declaration, context_count),
                context_parameter_identities: self
                    .property_context_parameter_identities(declaration, context_count),
                getter,
                setter: setter.map(Box::new),
                setter_visibility,
                setter_parameter_name: self
                    .property_setter_parameter_name(declaration, context_count),
                is_const: header.flags.has(DeclarationFlags::CONST),
                implicit_integer_coercion: self
                    .index
                    .declaration_annotations(declaration)
                    .iter()
                    .any(|annotation| {
                        annotation.matches("kotlin/internal/ImplicitIntegerCoercion")
                    }),
                compile_time_constant: self.index.compile_time_constant(declaration).cloned(),
                metadata_constant_read: false,
                deprecated_hidden: self.declaration_is_hidden_at_use(declaration),
                accessor_availability: self.property_accessor_availability(declaration),
                is_final: true,
                visibility: header.visibility,
                owner: TypeName::ROOT,
                receiver_rank: 0,
                source_key: None,
                stable_declaration: Some(declaration),
                source_visible: property.source_visible,
                getter_declaration: None,
                setter_declaration: None,
                source_member: None,
                producer: crate::libraries::PropertyProducer::KotlinAccessor,
                read_stability: property_read_stability(
                    header.flags,
                    header.flags.has(DeclarationFlags::OPEN),
                    context_count != 0,
                ),
            });
        }
        properties.sort_by_key(|property| {
            property
                .stable_declaration
                .and_then(|declaration| self.index.source_order(declaration))
                .unwrap_or(u32::MAX)
        });
        properties
    }
}

impl SymbolSource for StreamedModuleSymbols<'_> {
    fn numeric_class_actualizations(&self, internal: TypeName) -> Option<Vec<Ty>> {
        let classifier = self.classifier(internal)?;
        let annotations = match classifier.stable_declaration {
            Some(stable) => self.index.declaration_applied_annotations(stable),
            None => &classifier.annotations,
        };
        crate::numeric_class::actualizations_of(annotations)
    }

    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        declaration_names::source_declaration_name(self, declaration)
    }

    fn actualized_expect(&self, internal: TypeName) -> Option<TypeName> {
        self.index
            .source_fragments()
            .actualizes_expect(self.source_file, internal)
            .then(|| self.index.type_alias_by_identity(internal))
            .flatten()
            .map(|alias| alias.target)
    }

    fn classifier_for_hierarchy(
        &self,
        internal: TypeName,
    ) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
        self.stable_classifier(internal)
    }

    fn sees_function(&self, function: &FunctionInfo) -> bool {
        self.sees_declaration(function.stable_declaration)
    }

    fn sees_property(&self, property: &crate::libraries::PropertyInfo) -> bool {
        self.sees_declaration(property.stable_declaration)
    }

    fn type_variable_bounds(&self, name: &str) -> Option<Vec<Ty>> {
        self.index.type_parameter_declared_bounds(name)
    }

    fn annotation_conventions(&self) -> &crate::symbol_source::AnnotationConventions {
        self.index.annotation_conventions()
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        self.index.source_package_child_exists(parent, name)
    }

    fn symbols(&self, namespace: SymbolNamespace, name: &str) -> std::sync::Arc<ResolvedSymbols> {
        if let Some(record) = self.built_record(namespace, name) {
            return record;
        }
        let record = std::sync::Arc::new(self.build_record(namespace, name));
        self.cache
            .get()
            .records
            .borrow_mut()
            .entry((self.source_file, namespace))
            .or_default()
            .insert(name.into(), record.clone());
        record
    }

    fn classifier_symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<ClassifierFacet> {
        std::sync::Arc::new(match self.built_record(namespace, name) {
            Some(record) => record.classifier_facet(),
            None => self.classifier_half(namespace, name),
        })
    }
}

impl StreamedModuleSymbols<'_> {
    /// The record this source view already built for the key.
    fn built_record(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> Option<std::sync::Arc<ResolvedSymbols>> {
        let cache = self.cache.get();
        cache.prepare(self.index.declaration_count());
        cache
            .records
            .borrow()
            .get(&(self.source_file, namespace))
            .and_then(|records| records.get(name))
            .cloned()
    }

    /// The classifier the key names in this source view, which needs no callable.
    fn classifier_half(&self, namespace: SymbolNamespace, name: &str) -> ClassifierFacet {
        let ordinary_classifier = namespace.existing_classifier(name).filter(|internal| {
            self.index
                .classifier_in_source(*internal, self.source_file)
                .is_some()
        });
        let type_alias = self.type_alias_at(namespace, name);
        let classifier_name = type_alias
            .as_ref()
            .map(|alias| alias.target)
            .or(ordinary_classifier);
        let classifier = classifier_name
            .and_then(|internal| self.stable_classifier(internal))
            .map(|classifier| self.with_visible_constructors(classifier));
        // A classifier of a fragment that refines this one is no candidate in it either.
        let hidden = classifier.as_ref().is_some_and(|classifier| {
            !self.index.source_sees(
                self.source_file,
                classifier.source_file,
                classifier.stable_declaration,
            )
        });
        if hidden {
            return ClassifierFacet::default();
        }
        ClassifierFacet {
            classifier_name,
            classifier_declaration: type_alias
                .map(crate::libraries::ClassifierDeclaration::TypeAlias)
                .or_else(|| {
                    ordinary_classifier.map(crate::libraries::ClassifierDeclaration::Ordinary)
                }),
            classifier,
            builtin_classifier: false,
        }
    }

    fn build_record(&self, namespace: SymbolNamespace, name: &str) -> ResolvedSymbols {
        let ClassifierFacet {
            classifier_name,
            classifier_declaration,
            classifier,
            builtin_classifier,
        } = self.classifier_half(namespace, name);
        let mut functions = FunctionSet::default();
        let mut properties = PropertySet::default();
        let in_package = matches!(namespace, SymbolNamespace::Package(_));
        let (companion_functions, top_level_functions): (Vec<_>, Vec<_>) = self
            .top_level_functions(namespace, name)
            .into_iter()
            .partition(|function| in_package && function.associated_classifier.is_some());
        let (companion_properties, top_level_properties): (Vec<_>, Vec<_>) = self
            .top_level_properties(namespace, name)
            .into_iter()
            .partition(|property| in_package && property.associated_classifier.is_some());
        functions.overloads.extend(top_level_functions);
        properties.overloads.extend(top_level_properties);
        if let SymbolNamespace::Classifier(owner) = namespace {
            let (associated_functions, associated_properties) =
                self.associated_companion_callables(owner, name);
            functions.overloads.extend(associated_functions);
            properties.overloads.extend(associated_properties);
        }
        // A HIDDEN-deprecated declaration stays in binary form but is never a Kotlin candidate.
        functions
            .overloads
            .retain(|function| !function.flags.deprecated_hidden);
        properties
            .overloads
            .retain(|property| !property.deprecated_hidden);
        let callables = Callables::from_parts(
            FunctionSet {
                overloads: functions.overloads,
            },
            PropertySet {
                overloads: properties.overloads,
            },
        );
        ResolvedSymbols {
            builtin_classifier,
            classifier_name,
            classifier_declaration,
            classifier,
            callables,
            companion_extensions: Callables::from_parts(
                FunctionSet {
                    overloads: companion_functions,
                },
                PropertySet {
                    overloads: companion_properties,
                },
            ),
            importable_declaration: classifier_name.is_some(),
        }
    }
}

fn parameters_for_classifier(names: &[String], bounds: &[Vec<Ty>]) -> Vec<Ty> {
    names
        .iter()
        .enumerate()
        .map(|(ordinal, name)| {
            Ty::ty_param(
                name,
                bounds
                    .get(ordinal)
                    .and_then(|bounds| bounds.first())
                    .copied()
                    .unwrap_or_else(|| Ty::obj("kotlin/Any")),
            )
        })
        .collect()
}

/// Whether a declaration with `receiver` is a candidate in `namespace`, and the classifier it is
/// associated with. A `companion { }` block member is one only in its classifier's namespace. A
/// written `companion fun C.f` is one only in its own package, where it is published in the
/// companion-extension facet and named through its classifier. Any other declaration is one only
/// in its own package. `None` when it is no candidate.
fn associated_classifier(
    flags: DeclarationFlags,
    receiver: Option<DeclaredReceiver>,
    namespace: SymbolNamespace,
    declaration_package: TypeName,
) -> Option<Option<TypeName>> {
    let classifier = receiver.and_then(DeclaredReceiver::associated_classifier);
    let block_owner = classifier.filter(|_| flags.has(DeclarationFlags::COMPANION_BLOCK_MEMBER));
    namespace
        .publishes_top_level_callable(declaration_package, block_owner)
        .then_some(classifier)
}
