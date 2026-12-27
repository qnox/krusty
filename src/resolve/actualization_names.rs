//! Resolver-owned classifier bindings consumed by compact expect/actual matching.
//!
//! Header actualization runs before full signature solving because it decides which declaration
//! subtree survives. It still must not interpret imports or manufacture identities from spelling.
//! This module runs the ordinary provider-backed classifier scope tower once and publishes only
//! stable identities back to the compact header phase.

use super::*;

struct HeaderModuleClassifiers<'a> {
    declarations: &'a crate::fx_hash::HashSet<TypeName>,
}

impl SymbolSource for HeaderModuleClassifiers<'_> {
    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        match declaration {
            crate::libraries::ClassifierDeclarationKey::Ordinary(identity) => {
                self.declarations.contains(&identity).then_some(None)
            }
            crate::libraries::ClassifierDeclarationKey::TypeAlias(_) => None,
        }
    }

    fn symbols(
        &self,
        namespace: crate::symbol_source::SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        let candidate = namespace
            .existing_classifier(name)
            .filter(|candidate| self.declarations.contains(candidate));
        candidate.map_or_else(
            || std::sync::Arc::new(crate::libraries::ResolvedSymbols::default()),
            |classifier| {
                std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                    builtin_classifier: false,
                    classifier_name: Some(classifier),
                    classifier_declaration: Some(
                        crate::libraries::ClassifierDeclaration::Ordinary(classifier),
                    ),
                    classifier: Some(std::sync::Arc::new(
                        crate::libraries::LibraryType::declaration_header(),
                    )),
                    callables: crate::libraries::Callables::default(),
                    companion_extensions: crate::libraries::Callables::None,
                    importable_declaration: true,
                })
            },
        )
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        let Some(package) = crate::types::existing_type_name_child(parent, name) else {
            return false;
        };
        self.declarations.iter().any(|declaration| {
            let mut current = declaration.parent();
            while let Some(owner) = current {
                if owner == package {
                    return true;
                }
                current = owner.parent();
            }
            false
        })
    }
}

struct ResolverInputs<'a> {
    module: HeaderModuleClassifiers<'a>,
    scopes: Vec<Option<crate::symbol_resolver::FunctionImportScope>>,
    platform: &'a dyn SemanticPlatform,
}

impl ResolverInputs<'_> {
    fn resolve(&self, source: crate::fir::SourceFileId, spelling: &str) -> Option<TypeName> {
        let scope = self.scopes.get(source.raw() as usize)?.as_ref()?;
        let resolver = crate::symbol_resolver::SymbolResolver::new_import_scoped_with_module(
            self.platform,
            &self.module,
            scope,
        );
        match resolver
            .qualified_type_classifier_binding_in_scope(spelling)
            .0
        {
            crate::symbol_resolver::CandidateSelectionWithTies::Selected(path) => {
                Some(path.selected.classifier)
            }
            crate::symbol_resolver::CandidateSelectionWithTies::None
            | crate::symbol_resolver::CandidateSelectionWithTies::Ambiguous(_) => None,
        }
    }
}

fn resolver_inputs<'a>(
    headers: &crate::fir::StreamedHeaderModule,
    platform: &'a dyn SemanticPlatform,
    declarations: &'a crate::fx_hash::HashSet<TypeName>,
) -> ResolverInputs<'a> {
    let module = HeaderModuleClassifiers { declarations };
    let source = crate::symbol_source::CompositeSource::new(vec![
        &module as &dyn SymbolSource,
        platform as &dyn SymbolSource,
    ]);
    let scopes = (0..headers.sources.len())
        .map(|index| {
            let source_id = crate::fir::SourceFileId::from_raw(index as u32);
            headers.scopes.file(source_id)?;
            let imports = compact_source_imports(headers, source_id)?;
            let mut explicit = Vec::new();
            let mut stars = Vec::new();
            for import in imports {
                if import.wildcard {
                    let owner = match qualifier_path(&import.path, &source, None).ok()? {
                        ResolvedQualifier::Package(package) => package,
                        ResolvedQualifier::Classifier(classifier) => classifier,
                        ResolvedQualifier::Value => return None,
                    };
                    if !stars.contains(&owner) {
                        stars.push(owner);
                    }
                    continue;
                }
                let (parent, declared_name) = import
                    .path
                    .rsplit_once('.')
                    .unwrap_or(("", import.path.as_str()));
                let owner = if parent.is_empty() {
                    crate::symbol_source::SymbolNamespace::Package(TypeName::ROOT)
                } else {
                    match qualifier_path(parent, &source, None).ok()? {
                        ResolvedQualifier::Package(package) => {
                            crate::symbol_source::SymbolNamespace::Package(package)
                        }
                        ResolvedQualifier::Classifier(classifier) => {
                            crate::symbol_source::SymbolNamespace::Classifier(classifier)
                        }
                        ResolvedQualifier::Value => return None,
                    }
                };
                explicit.push((
                    import.visible_name,
                    crate::symbol_resolver::CallableImport::new(owner, declared_name.to_owned()),
                ));
            }
            let own_package = headers.sources.get(source_id)?.package;
            let kotlin_defaults = super::source_package::kotlin_default_packages().to_vec();
            let platform_defaults = platform
                .platform_default_import_packages()
                .iter()
                .copied()
                .map(|package| super::source_package::identity(Some(package)))
                .collect();
            Some(crate::symbol_resolver::FunctionImportScope::new(
                explicit,
                [vec![own_package], stars, kotlin_defaults, platform_defaults],
            ))
        })
        .collect();
    ResolverInputs {
        module,
        scopes,
        platform,
    }
}

/// The classifiers whose nested classifiers are in scope for a header type of `declaration`,
/// innermost first: its enclosing classifiers. A classifier's own body is not in scope for its
/// header (`class C : Base { interface Base }`), so the walk starts at the declaration's owner.
fn lexical_classifier_owners(
    headers: &crate::fir::StreamedHeaderModule,
    declaration: crate::fir::DeclarationId,
) -> Vec<TypeName> {
    let mut owners = Vec::new();
    let mut current = headers
        .declarations
        .anchor(declaration)
        .and_then(|anchor| anchor.owner);
    while let Some(owner) = current {
        if let Some(stub) = headers
            .stub(owner)
            .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
        {
            if let Some((_, identity)) = compact_classifier_identity(headers, stub) {
                owners.push(identity);
            }
        }
        current = headers
            .declarations
            .anchor(owner)
            .and_then(|anchor| anchor.owner);
    }
    owners
}

/// A spelling whose complete path names a classifier nested in one of `owners`. An incomplete root
/// remains only a candidate; selection continues at the next classifier-scope rung.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LexicalClassifierLookup {
    NoRoot,
    Resolved(TypeName),
    UnresolvedSuffix,
}

fn lexically_nested_classifier(
    declarations: &crate::fx_hash::HashSet<TypeName>,
    owners: &[TypeName],
    segments: &[&str],
) -> LexicalClassifierLookup {
    let Some((first, rest)) = segments.split_first() else {
        return LexicalClassifierLookup::NoRoot;
    };
    let Some(root) = owners.iter().find_map(|owner| {
        owner
            .existing_nested_child(first)
            .filter(|nested| declarations.contains(nested))
    }) else {
        return LexicalClassifierLookup::NoRoot;
    };
    match rest.iter().try_fold(root, |classifier, segment| {
        classifier
            .existing_nested_child(segment)
            .filter(|nested| declarations.contains(nested))
    }) {
        Some(classifier) => LexicalClassifierLookup::Resolved(classifier),
        None => LexicalClassifierLookup::UnresolvedSuffix,
    }
}

struct TypeContext<'a> {
    source: crate::fir::SourceFileId,
    owners: &'a [TypeName],
}

fn bind_type(
    headers: &crate::fir::StreamedHeaderModule,
    resolver: &ResolverInputs<'_>,
    bindings: &mut crate::fir::ActualizationTypeBindings,
    context: &TypeContext<'_>,
    syntax: crate::fir::HeaderTypeId,
    visited: &mut crate::fx_hash::HashSet<(crate::fir::SourceFileId, crate::fir::HeaderTypeId)>,
) {
    let source = context.source;
    if !visited.insert((source, syntax)) {
        return;
    }
    let Some(ty) = headers.syntax.ty(syntax) else {
        return;
    };
    match ty.kind {
        crate::fir::HeaderTypeKind::Classifier {
            detail,
            abbreviated_argument,
        } => {
            if let Some(detail) = headers.syntax.classifier_type(detail) {
                let segments = headers
                    .syntax
                    .type_path(detail.path)
                    .iter()
                    .filter_map(|segment| headers.lookup_names.get(*segment))
                    .collect::<Vec<_>>();
                let classifier = match lexically_nested_classifier(
                    resolver.module.declarations,
                    context.owners,
                    &segments,
                ) {
                    LexicalClassifierLookup::Resolved(classifier) => Some(classifier),
                    LexicalClassifierLookup::NoRoot | LexicalClassifierLookup::UnresolvedSuffix => {
                        resolver.resolve(source, &segments.join("."))
                    }
                };
                if let Some(classifier) = classifier {
                    bindings.bind_type(source, syntax, classifier);
                }
                for &argument in headers.syntax.type_operands(detail.arguments) {
                    bind_type(headers, resolver, bindings, context, argument, visited);
                }
            }
            if let Some(argument) = abbreviated_argument {
                bind_type(headers, resolver, bindings, context, argument, visited);
            }
        }
        crate::fir::HeaderTypeKind::Function {
            parameters, result, ..
        } => {
            for &parameter in headers.syntax.type_operands(parameters) {
                bind_type(headers, resolver, bindings, context, parameter, visited);
            }
            if let Some(result) = result {
                bind_type(headers, resolver, bindings, context, result, visited);
            }
        }
    }
}

/// What a `typealias` without `actual` abbreviates.
fn plain_alias(
    headers: &crate::fir::StreamedHeaderModule,
    stub: &crate::fir::DeclarationStub,
) -> Option<crate::fir::PlainAlias> {
    if stub.flags.has(crate::fir::DeclarationFlags::ACTUAL) {
        return None;
    }
    let crate::fir::HeaderDeclarationKind::TypeAlias {
        type_parameters,
        target,
        ..
    } = headers.syntax.declaration(stub.id)?.kind
    else {
        return None;
    };
    Some(crate::fir::PlainAlias {
        type_parameters: headers
            .syntax
            .type_parameters(type_parameters)
            .iter()
            .map(|parameter| parameter.name)
            .collect(),
        target,
        source: stub.source,
    })
}

pub(crate) fn actualization_type_bindings(
    headers: &crate::fir::StreamedHeaderModule,
    platform: &dyn SemanticPlatform,
) -> crate::fir::ActualizationTypeBindings {
    let declarations = headers
        .source_classifier_names()
        .into_iter()
        .chain(headers.stubs.iter().filter_map(|stub| {
            (stub.kind == crate::fir::DeclarationKind::TypeAlias)
                .then(|| compact_classifier_identity(headers, stub).map(|(_, identity)| identity))
                .flatten()
        }))
        .collect::<crate::fx_hash::HashSet<_>>();
    let resolver = resolver_inputs(headers, platform, &declarations);
    let mut bindings = crate::fir::ActualizationTypeBindings::default();
    let mut visited = crate::fx_hash::HashSet::default();
    let is_classifier = |stub: &&crate::fir::DeclarationStub| {
        matches!(
            stub.kind,
            crate::fir::DeclarationKind::Classifier | crate::fir::DeclarationKind::TypeAlias
        )
    };
    for stub in headers.stubs.iter().filter(is_classifier) {
        if let Some((_, identity)) = compact_classifier_identity(headers, stub) {
            bindings.bind_declaration(stub.id, identity);
            if let Some(alias) = plain_alias(headers, stub) {
                bindings.bind_plain_alias(identity, alias);
            }
        }
    }
    // A classifier's header roots include its primary constructor's parameter types, which the
    // constructor also owns and which see the classifier's nested classifiers. Each type binds
    // once, so members bind first, in their own scope, and a classifier then binds only what is
    // its alone: supertypes and bounds, outside its body.
    let (classifiers, members): (Vec<&crate::fir::DeclarationStub>, Vec<_>) =
        headers.stubs.iter().partition(is_classifier);
    for stub in members.into_iter().chain(classifiers) {
        let owners = lexical_classifier_owners(headers, stub.id);
        let context = TypeContext {
            source: stub.source,
            owners: &owners,
        };
        for syntax in headers.syntax.declaration_type_roots(stub.id) {
            bind_type(
                headers,
                &resolver,
                &mut bindings,
                &context,
                syntax,
                &mut visited,
            );
        }
    }
    bind_inherited_dependency_members(headers, platform, &declarations, &mut bindings);
    bindings.bind_flexible_upper_classifiers(|lower| platform.platform_flexible_upper_bound(lower));
    bindings
}

/// Publish, for each source classifier with dependency supertypes, the members the shared member
/// hierarchy selects for them: the header matcher has no headers for those members, but they belong
/// to the classifier's member scope. Only the names an `expect` declaration lists as a member are
/// asked for.
fn bind_inherited_dependency_members(
    headers: &crate::fir::StreamedHeaderModule,
    platform: &dyn SemanticPlatform,
    declarations: &crate::fx_hash::HashSet<TypeName>,
    bindings: &mut crate::fir::ActualizationTypeBindings,
) {
    let expected_names = expected_member_names(headers);
    for stub in headers
        .stubs
        .iter()
        .filter(|stub| stub.kind == crate::fir::DeclarationKind::TypeAlias)
    {
        // An `actual typealias` answers for its target's member scope. A target in this module
        // has headers the matcher reads directly; a dependency or Java target has none, so its
        // selected members are published under the alias.
        let Some(crate::fir::HeaderDeclarationKind::TypeAlias { target, .. }) =
            headers.syntax.declaration(stub.id).map(|value| value.kind)
        else {
            continue;
        };
        let generic = has_type_arguments(headers, target);
        let Some(target) = bindings
            .bound_type(stub.source, target)
            .filter(|target| !declarations.contains(target))
        else {
            continue;
        };
        // A provider's variance list states every type parameter or none of them: a list of
        // another length proves nothing about the class, so nothing is bound for it.
        if let Some(class) = crate::symbol_source::SymbolSource::classifier(platform, target)
            .filter(|class| class.type_param_variances.len() == class.type_params.len())
        {
            bindings.bind_dependency_target_variances(stub.id, class.type_param_variances.to_vec());
        }
        // Constructors keep the target's declaration-owned class formals. Inherited member
        // projection needs the applied receiver, which this header pass supplies only for
        // non-generic dependency scopes.
        let mut constructors = dependency_constructors(platform, target);
        if !generic {
            bindings.publish_dependency_scope(stub.id);
            let receiver = crate::types::Ty::obj_name(target);
            for name in &expected_names {
                let members = inherited_members(platform, receiver, name);
                constructors.records.extend(members.records);
                constructors.unprojected.extend(members.unprojected);
            }
            bindings.bind_dependency_target_source_supertypes(
                stub.id,
                source_supertypes(platform, declarations, target),
            );
        }
        for (kind, name) in constructors.unprojected {
            bindings.bind_unprojected_member(stub.id, kind, name);
        }
        bindings.bind_inherited_dependency_members(stub.id, constructors.records);
    }
    if expected_names.is_empty() {
        return;
    }
    for stub in headers
        .stubs
        .iter()
        .filter(|stub| stub.kind == crate::fir::DeclarationKind::Classifier)
    {
        let Some(crate::fir::HeaderDeclarationKind::Classifier {
            supertypes, base, ..
        }) = headers.syntax.declaration(stub.id).map(|value| value.kind)
        else {
            continue;
        };
        let dependency_supertypes = base
            .into_iter()
            .chain(headers.syntax.type_operands(supertypes).iter().copied())
            // A written type argument specializes the supertype's members; the receiver built
            // below carries only the classifier, so such a supertype contributes nothing.
            .filter(|supertype| !has_type_arguments(headers, *supertype))
            .filter_map(|supertype| bindings.bound_type(stub.source, supertype))
            .filter(|supertype| !declarations.contains(supertype))
            .map(crate::types::Ty::obj_name)
            .collect::<Vec<_>>();
        if dependency_supertypes.is_empty() {
            continue;
        }
        let receiver = crate::types::Ty::intersection(&dependency_supertypes);
        let members = expected_names
            .iter()
            .flat_map(|name| inherited_members(platform, receiver, name).records)
            .collect();
        bindings.bind_inherited_dependency_members(stub.id, members);
    }
}

/// The classifiers of this module a dependency `target` extends, directly or through other
/// dependency classifiers, in breadth-first order. A Java class compiled with the module can
/// extend a Kotlin class or interface of it; those members are in the target's scope, with headers
/// of their own rather than records.
fn source_supertypes(
    platform: &dyn SemanticPlatform,
    declarations: &crate::fx_hash::HashSet<TypeName>,
    target: TypeName,
) -> Vec<TypeName> {
    let mut found = Vec::new();
    let mut visited = vec![target];
    let mut next = 0;
    while next < visited.len() {
        let current = visited[next];
        next += 1;
        let Some(class) = crate::symbol_source::SymbolSource::classifier(platform, current) else {
            continue;
        };
        for supertype in class.supertypes.iter() {
            if visited.contains(&supertype) {
                continue;
            }
            visited.push(supertype);
            if declarations.contains(&supertype) {
                found.push(supertype);
            }
        }
    }
    found
}

/// The constructors an `actual typealias` to a dependency class makes available: they are the
/// target's own, not inherited, and an `expect` constructor is implemented by the one that agrees
/// on its value parameters. kotlinc gives a Java annotation the constructor of its elements, which
/// the provider publishes as the annotation's parameter list. Constructor contexts are the
/// leading declared parameters, with the value parameters following in declaration order.
fn dependency_constructors(platform: &dyn SemanticPlatform, target: TypeName) -> InheritedMembers {
    let mut members = InheritedMembers::default();
    let Some(class) = crate::symbol_source::SymbolSource::classifier(platform, target) else {
        return members;
    };
    let annotation = class.kind == crate::libraries::TypeKind::Annotation;
    let record = |parameters: &[crate::types::Ty],
                  names: &[String],
                  defaults: crate::libraries::ParamFlags| {
        crate::fir::InheritedDependencyMember {
            kind: crate::fir::DeclarationKind::Constructor,
            actual_target: None,
            name: String::new(),
            parameters: parameters.into(),
            parameter_names: names.into(),
            // kotlinc states a constructor's result as the class it constructs.
            result: crate::types::Ty::obj_name(target),
            constructor_class_formals: class.type_params.clone().into_boxed_slice(),
            constructor_vararg: None,
            constructor_context_count: 0,
            mutable: false,
            operator: false,
            infix: false,
            inline: false,
            java_field: false,
            annotation_constructor: annotation.then(|| crate::fir::AnnotationConstructorDefaults {
                defaulted: (0..parameters.len())
                    .map(|index| defaults.get(index).copied().unwrap_or(false))
                    .collect(),
            }),
        }
    };
    let unprojected = (crate::fir::DeclarationKind::Constructor, String::new());
    for constructor in class
        .constructors
        .iter()
        .filter(|constructor| crate::symbol_resolver::member_is_inheritable(constructor.visibility))
    {
        if constructor.context_count > constructor.constructor_declaration_params().len() {
            members.unprojected.push(unprojected.clone());
            continue;
        }
        let mut shape = record(
            constructor.constructor_declaration_params(),
            &source_parameter_names(&constructor.call_sig),
            constructor.call_sig.param_defaults,
        );
        shape.actual_target =
            constructor
                .external_identity
                .map(|external| crate::source::ActualizedAliasCallable {
                    external,
                    receiver: shape.result,
                });
        shape.constructor_vararg = constructor.call_sig.vararg_index;
        shape.constructor_context_count = constructor.context_count;
        members.records.push(shape);
    }

    if !class.is_kotlin && annotation {
        for list in class
            .named_parameter_lists
            .iter()
            .filter(|list| list.annotation.is_some())
        {
            if list.types.len() != list.names.len() {
                members.unprojected.push(unprojected.clone());
                continue;
            }
            let mut shape = record(&list.types, &list.names, list.defaults);
            shape.constructor_vararg = list.vararg;
            members.records.push(shape);
        }
    }
    members
}

fn has_type_arguments(
    headers: &crate::fir::StreamedHeaderModule,
    supertype: crate::fir::HeaderTypeId,
) -> bool {
    let Some(crate::fir::HeaderTypeKind::Classifier { detail, .. }) =
        headers.syntax.ty(supertype).map(|ty| ty.kind)
    else {
        return true;
    };
    headers
        .syntax
        .classifier_type(detail)
        .is_none_or(|detail| !headers.syntax.type_operands(detail.arguments).is_empty())
}

/// The members of one name the shared member hierarchy selects for `receiver`, normalized to the
/// evidence an `expect` member states. The hierarchy has already decided inheritance, overriding
/// and specialization, so a member a nearer declaration overrides is absent. Private members are
/// never inherited, and a Java field is kept as a record that never matches a property. A member the record
/// cannot state is not projected into one it would then equal: one with context parameters, type
/// parameters, a modifier the record cannot carry (`suspend`) or `vararg`, an accessor with its own
/// availability or visibility, or a property synthesized from Java accessors. Its kind and name are
/// kept instead, so its presence is not mistaken for absence.
fn inherited_members(
    platform: &dyn SemanticPlatform,
    receiver: crate::types::Ty,
    name: &str,
) -> InheritedMembers {
    // Actualization matches declarations, not call candidates: a member hidden from calls (a
    // Java method's renamed builtin copy beside a declared `get`, a HIDDEN-deprecated member)
    // is still a member that can actualize, so two compatible ones are ambiguous.
    let callables =
        crate::symbol_resolver::member_declarations_in_hierarchy(platform, receiver, name);
    // A member the hierarchy also lists beside the one that overrides it (`String.length` and
    // `CharSequence.length`) is that one's overridden declaration, not a second member.
    let overridden = callables
        .functions()
        .iter()
        .flat_map(|function| function.callable.overridden_declarations.iter())
        .chain(
            callables
                .properties()
                .iter()
                .flat_map(|property| property.getter.overridden_declarations.iter()),
        )
        .collect::<Vec<_>>();
    let mut members = InheritedMembers::default();
    for function in callables.functions() {
        let declared = function
            .callable
            .declared_params
            .as_deref()
            .unwrap_or(&function.callable.params);
        // Neither an overridden declaration nor a member the class cannot see is in its scope.
        if overridden.iter().any(|over| {
            over.owner == function.callable.owner
                && *over.name == *name
                && *over.params == *declared
        }) || function.kind != crate::libraries::FnKind::Member
            || !crate::symbol_resolver::member_is_inheritable(function.callable.visibility)
        {
            continue;
        }
        if function.context_count != 0
            || function.flags.suspend
            || function.call_sig.vararg
            || function
                .generic_sig
                .as_ref()
                .is_some_and(|signature| !signature.formals.is_empty())
        {
            members
                .unprojected
                .push((crate::fir::DeclarationKind::Function, name.to_owned()));
            continue;
        }
        // Kotlin sees a Java annotation's element methods as its `val` properties.
        let annotation_element = function.callable.params.is_empty()
            && crate::symbol_source::SymbolSource::classifier(platform, function.callable.owner)
                .is_some_and(|owner| {
                    !owner.is_kotlin && owner.kind == crate::libraries::TypeKind::Annotation
                });
        if annotation_element {
            members.records.push(crate::fir::InheritedDependencyMember {
                kind: crate::fir::DeclarationKind::Property,
                actual_target: None,
                name: name.to_owned(),
                parameters: Box::default(),
                parameter_names: Box::default(),
                result: function.callable.ret,
                mutable: false,
                operator: false,
                infix: false,
                inline: false,
                java_field: false,
                annotation_constructor: None,
                constructor_class_formals: Box::default(),
                constructor_vararg: None,
                constructor_context_count: 0,
            });
            continue;
        }
        members.records.push(crate::fir::InheritedDependencyMember {
            kind: crate::fir::DeclarationKind::Function,
            name: name.to_owned(),
            actual_target: function
                .callable
                .external_identity
                .map(|external| crate::source::ActualizedAliasCallable { external, receiver }),
            parameters: function.callable.params.clone().into_boxed_slice(),
            parameter_names: source_parameter_names(&function.call_sig).into_boxed_slice(),
            result: function.callable.ret,
            mutable: false,
            operator: function.flags.operator,
            infix: function.flags.infix,
            inline: function.flags.inline != crate::libraries::InlineKind::None,
            java_field: false,
            annotation_constructor: None,
            constructor_class_formals: Box::default(),
            constructor_vararg: None,
            constructor_context_count: 0,
        });
    }
    for property in callables.properties() {
        if overridden.iter().any(|over| {
            over.owner == property.owner && *over.name == *name && over.params.is_empty()
        }) || property.kind != crate::libraries::PropKind::Member
            || !crate::symbol_resolver::member_is_inheritable(property.visibility)
        {
            continue;
        }
        // kotlinc's matcher does not match a Java field against a property (KT-63667). The field
        // is still a member of its name, which it lists beneath the owed property.
        if property.producer == crate::libraries::PropertyProducer::Field {
            members.records.push(crate::fir::InheritedDependencyMember {
                kind: crate::fir::DeclarationKind::Property,
                actual_target: None,
                name: name.to_owned(),
                parameters: Box::default(),
                parameter_names: Box::default(),
                result: property.ty,
                mutable: property.setter.is_some(),
                operator: false,
                infix: false,
                inline: false,
                java_field: true,
                annotation_constructor: None,
                constructor_class_formals: Box::default(),
                constructor_vararg: None,
                constructor_context_count: 0,
            });
            continue;
        }
        if property.producer != crate::libraries::PropertyProducer::KotlinAccessor
            || property.context_count != 0
            || !property.formals.is_empty()
            || !property.readable()
            || property.setter.as_ref().is_some_and(|_| {
                !property.accessor_availability.setter
                    || property.setter_visibility != property.visibility
            })
        {
            members
                .unprojected
                .push((crate::fir::DeclarationKind::Property, name.to_owned()));
            continue;
        }
        members.records.push(crate::fir::InheritedDependencyMember {
            kind: crate::fir::DeclarationKind::Property,
            actual_target: None,
            name: name.to_owned(),
            parameters: Box::default(),
            parameter_names: Box::default(),
            result: property.ty,
            mutable: property.setter.is_some(),
            operator: false,
            infix: false,
            inline: false,
            java_field: false,
            annotation_constructor: None,
            constructor_class_formals: Box::default(),
            constructor_vararg: None,
            constructor_context_count: 0,
        });
    }
    members
}

/// The members of one name a dependency classifier's scope holds: those projected into records,
/// and the kind and name of each one that is there but has a shape a record cannot state.
#[derive(Default)]
struct InheritedMembers {
    records: Vec<crate::fir::InheritedDependencyMember>,
    unprojected: Vec<(crate::fir::DeclarationKind, String)>,
}

/// The distinct names of the members declared inside an `expect` classifier's body, nested
/// classifiers' members included.
fn expected_member_names(headers: &crate::fir::StreamedHeaderModule) -> Vec<String> {
    let inside_expect = |declaration: crate::fir::DeclarationId| {
        let mut owner = headers
            .declarations
            .anchor(declaration)
            .and_then(|anchor| anchor.owner);
        while let Some(current) = owner {
            if headers.stubs.iter().any(|stub| {
                stub.id == current && stub.flags.has(crate::fir::DeclarationFlags::EXPECT)
            }) {
                return true;
            }
            owner = headers
                .declarations
                .anchor(current)
                .and_then(|anchor| anchor.owner);
        }
        false
    };
    let mut names = std::collections::BTreeSet::new();
    for stub in headers.stubs.iter().filter(|stub| {
        matches!(
            stub.kind,
            crate::fir::DeclarationKind::Function | crate::fir::DeclarationKind::Property
        )
    }) {
        if let Some(name) = stub
            .lookup_name
            .and_then(|name| headers.lookup_names.get(name))
        {
            if inside_expect(stub.id) {
                names.insert(name.to_string());
            }
        }
    }
    names.into_iter().collect()
}

#[cfg(test)]
pub(crate) fn resolve_actualization_classifier_for_test(
    headers: &crate::fir::StreamedHeaderModule,
    source: crate::fir::SourceFileId,
    spelling: &str,
) -> Option<TypeName> {
    let declarations = headers
        .source_classifier_names()
        .into_iter()
        .chain(headers.stubs.iter().filter_map(|stub| {
            (stub.kind == crate::fir::DeclarationKind::TypeAlias)
                .then(|| compact_classifier_identity(headers, stub).map(|(_, identity)| identity))
                .flatten()
        }))
        .collect::<crate::fx_hash::HashSet<_>>();
    let platform = crate::libraries::EmptySymbolSource;
    resolver_inputs(headers, &platform, &declarations).resolve(source, spelling)
}

/// The parameter names a dependency declaration states: its ordinary parameter names, or else the
/// ones a Java declaration wrote, which its provider publishes as parameter identities because a
/// Java declaration takes no named argument.
fn source_parameter_names(call_sig: &crate::libraries::CallSig) -> Vec<String> {
    if !call_sig.param_names.is_empty() {
        return call_sig.param_names.clone();
    }
    call_sig
        .parameter_identities
        .iter()
        .map(|identity| match identity {
            crate::fir::ResolvedParameterIdentity::Source(name) => Some(name.to_string()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selected_lexical_root_does_not_backtrack_after_an_unresolved_suffix() {
        let owner = crate::types::type_name("sample/Outer");
        let root = crate::types::type_name("sample/Outer$Root");
        let leaf = crate::types::type_name("sample/Outer$Root$Leaf");
        let declarations = [root, leaf].into_iter().collect();

        assert_eq!(
            lexically_nested_classifier(&declarations, &[owner], &["Root", "Leaf"]),
            LexicalClassifierLookup::Resolved(leaf)
        );
        assert_eq!(
            lexically_nested_classifier(&declarations, &[owner], &["Root", "Missing"]),
            LexicalClassifierLookup::UnresolvedSuffix
        );
        assert_eq!(
            lexically_nested_classifier(&declarations, &[owner], &["Other", "Leaf"]),
            LexicalClassifierLookup::NoRoot
        );
    }

    struct DependencyClassifiers(crate::fx_hash::HashSet<TypeName>);

    impl SymbolSource for DependencyClassifiers {
        fn symbols(
            &self,
            namespace: crate::symbol_source::SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
            let candidate = namespace
                .existing_classifier(name)
                .filter(|candidate| self.0.contains(candidate));
            candidate.map_or_else(
                || std::sync::Arc::new(crate::libraries::ResolvedSymbols::default()),
                |classifier| {
                    std::sync::Arc::new(crate::libraries::ResolvedSymbols {
                        companion_extensions: crate::libraries::Callables::None,
                        builtin_classifier: false,
                        classifier_name: Some(classifier),
                        classifier_declaration: Some(
                            crate::libraries::ClassifierDeclaration::Ordinary(classifier),
                        ),
                        classifier: Some(std::sync::Arc::new(
                            crate::libraries::LibraryType::declaration_header(),
                        )),
                        callables: crate::libraries::Callables::default(),
                        importable_declaration: true,
                    })
                },
            )
        }

        fn package_exists(&self, parent: TypeName, name: &str) -> bool {
            let Some(package) = crate::types::existing_type_name_child(parent, name) else {
                return false;
            };
            self.0.iter().any(|declaration| {
                let mut current = declaration.parent();
                while let Some(owner) = current {
                    if owner == package {
                        return true;
                    }
                    current = owner.parent();
                }
                false
            })
        }
    }

    impl SemanticPlatform for DependencyClassifiers {}

    fn headers(platform_import: &str) -> crate::fir::StreamedHeaderModule {
        let platform_source = format!(
            "// LANGUAGE: +MultiPlatformProjects\n\
             package fixture\n\
             import {platform_import}.*\n\
             actual fun consume(value: Marker): Int = 1\n"
        );
        let texts = [
            "// LANGUAGE: +MultiPlatformProjects\n\
             package fixture\n\
             import dependency.left.*\n\
             expect fun consume(value: Marker): Int\n",
            platform_source.as_str(),
        ];
        let inputs = texts
            .iter()
            .enumerate()
            .map(|(index, text)| {
                crate::source::SourceInput::kotlin(text).with_file_stem(if index == 0 {
                    "Common"
                } else {
                    "Platform"
                })
            })
            .collect::<Vec<_>>();
        let mut diagnostics = crate::diag::DiagSink::new();
        let files = texts
            .iter()
            .map(|text| {
                crate::frontend::parse_source_with_detected_features(text, &mut diagnostics)
            })
            .collect::<Vec<_>>();
        assert_eq!(diagnostics.diags.len(), 0, "{:?}", diagnostics.diags);
        crate::fir::inventory_parsed_source_headers(&inputs, &files)
    }

    #[test]
    fn dependency_wildcards_bind_through_the_provider_before_actualization() {
        let platform = DependencyClassifiers(
            [
                crate::types::type_name("dependency/left/Marker"),
                crate::types::type_name("dependency/right/Marker"),
                crate::types::type_name("kotlin/Int"),
            ]
            .into_iter()
            .collect(),
        );

        let same = headers("dependency.left");
        let bindings = actualization_type_bindings(&same, &platform);
        assert_eq!(crate::fir::actualization(&same, &bindings).pairs.len(), 1);

        let different = headers("dependency.right");
        let bindings = actualization_type_bindings(&different, &platform);
        let actualization = crate::fir::actualization(&different, &bindings);
        assert!(actualization.pairs.is_empty());
        assert_eq!(actualization.mismatches.incompatible.len(), 1);
    }
}
