//! Applied classifier hierarchy and receiver projection.

use super::{ty_subst_keep_unbound, unify_ty_from_symbols, GSigBinds};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName};

pub(crate) use crate::libraries::classifier_bindings;

/// The classifier whose declarations form an expression type's member scope. `Nothing` has no
/// instances of its own, but Kotlin still exposes the ordinary `Any` members on a bottom-typed
/// expression. This projection is only for dispatch-member lookup and applicability; extension
/// receivers continue to use the expression's actual type.
pub(crate) fn member_scope_receiver(receiver: Ty) -> Ty {
    match receiver.kind() {
        TyKind::Nothing => Ty::obj_name(crate::types::wk::any()),
        TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => member_scope_receiver(bound),
        // `T & Any` has the members of `T`'s bounds; its non-null view drops the `?` of the bound.
        TyKind::DefinitelyNotNull(parameter) => member_scope_receiver(parameter).non_null(),
        TyKind::BYTE => Ty::obj("kotlin/Byte"),
        TyKind::SHORT => Ty::obj("kotlin/Short"),
        TyKind::INT => Ty::obj("kotlin/Int"),
        TyKind::LONG => Ty::obj("kotlin/Long"),
        TyKind::FLOAT => Ty::obj("kotlin/Float"),
        TyKind::DOUBLE => Ty::obj("kotlin/Double"),
        TyKind::BOOLEAN => Ty::obj("kotlin/Boolean"),
        TyKind::CHAR => Ty::obj("kotlin/Char"),
        TyKind::UBYTE => Ty::obj("kotlin/UByte"),
        TyKind::USHORT => Ty::obj("kotlin/UShort"),
        TyKind::UINT => Ty::obj("kotlin/UInt"),
        TyKind::ULONG => Ty::obj("kotlin/ULong"),
        TyKind::STRING => Ty::obj("kotlin/String"),
        _ => receiver,
    }
}

/// Whether a non-null semantic type owns a classifier/function/intersection member scope. This is
/// the shared structural gate for member inventory; it does not perform lookup or reinterpret a
/// failed receiver through another origin. `Unit` is the semantic spelling of the `kotlin.Unit`
/// object type, so it owns that classifier's member scope like any other object type.
pub(crate) fn supports_member_lookup(receiver: Ty) -> bool {
    matches!(
        receiver.non_null().kind(),
        TyKind::Unit
            | TyKind::STRING
            | TyKind::Obj(..)
            | TyKind::TyParam(..)
            | TyKind::Var(..)
            | TyKind::DefinitelyNotNull(_)
            | TyKind::Fun(..)
            | TyKind::Intersection(_)
    )
}

/// Lookup for a classifier inherited through a supertype's nested-class scope. Providers expose the
/// declaration record only; core applies structural nesting and access rules.
pub(crate) fn inherited_classifier_shape(
    source: &dyn SymbolSource,
    internal: TypeName,
    inheritor: TypeName,
) -> Option<std::sync::Arc<crate::libraries::LibraryType>> {
    use crate::libraries::ClassifierAccess;

    let classifier = source.classifier(internal)?;
    if !classifier.is_nested {
        return None;
    }
    let accessible = match classifier.access {
        ClassifierAccess::Public | ClassifierAccess::Protected => true,
        ClassifierAccess::Internal => classifier.source_file.is_some(),
        ClassifierAccess::PackagePrivate => inheritor.namespace() == internal.namespace(),
        ClassifierAccess::Private => false,
    };
    accessible.then_some(classifier)
}

/// Direct applied supertypes derived from one classifier record. Providers publish symbolic templates;
/// core owns substitution and every transitive traversal.
pub(crate) fn direct_supertypes(source: &dyn SymbolSource, ty: Ty) -> Vec<Ty> {
    // A function type is the function classifier of its arity and kind: `() -> R` is
    // `kotlin.Function0<R>`, `(P) -> R` is `Function1<P, R>`, and `suspend () -> R` is
    // `kotlin.coroutines.SuspendFunction0<R>`. Every `FunctionN` / `SuspendFunctionN` extends the
    // arity-independent `kotlin.Function<R>`. The normalized `FunctionN` declaration records that
    // second edge; keeping it there makes a missing classifier record a frontend error instead of
    // silently bypassing the provider with a parallel hierarchy path.
    let receiver = ty.non_null();
    if receiver.is_fun() {
        return vec![crate::libraries::function_classifiers::supertype_classifier(receiver)];
    }
    source.project_nominal_supertypes(ty).unwrap_or_default()
}

/// The rung of `kotlin.Any`, which follows every other type wherever it stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnyRung {
    /// Past every type that lists it, so a redeclaration of one of its members hides `Any`'s: what
    /// a class has to implement is read this way.
    Farthest,
    /// The nearest rung that lists it: a call reads `Any`'s member beside a redeclaration that
    /// only some supertypes inherit. kotlinc calls `Object.toString` for `I3 : I1, I2` where only
    /// `I2` redeclares it.
    Nearest,
}

/// `root` and its applied supertypes in override order: every type comes before all of its
/// supertypes, and its rung is the longest chain that reaches it from `root`. A member lookup that
/// takes the nearest rung therefore never prefers a declaration over one that overrides it, however
/// short the other path to the overridden declaration is (`class C : I, Base()` where `Base`'s
/// superclass overrides a property of `I`'s superinterface). The components of an intersection all
/// stand at its own rung.
///
/// `declaration_of` is asked once per type, for what the caller reads there and the type's direct
/// supertypes; the answer comes back beside the type.
pub(crate) fn override_ordered_hierarchy<D>(
    root: Ty,
    any: AnyRung,
    mut declaration_of: impl FnMut(Ty) -> (D, Vec<Ty>),
) -> Vec<(Ty, u32, D)> {
    fn components(ty: Ty) -> Vec<Ty> {
        match intersection_components(ty) {
            Some(parts) => parts.iter().copied().flat_map(components).collect(),
            None => vec![ty],
        }
    }
    let roots = components(root);
    // Reverse postorder of a depth-first walk is a topological order. Parents are walked last to
    // first so that the reversal leaves unrelated supertypes in declaration order.
    let mut postorder = Vec::new();
    let mut declarations = crate::fx_hash::HashMap::default();
    let mut pending = roots.iter().map(|&root| (root, false)).collect::<Vec<_>>();
    while let Some((current, expanded)) = pending.pop() {
        if expanded {
            postorder.push(current);
        } else if let std::collections::hash_map::Entry::Vacant(entry) = declarations.entry(current)
        {
            let (declaration, direct) = declaration_of(current);
            let direct = direct.into_iter().flat_map(components).collect::<Vec<_>>();
            pending.push((current, true));
            pending.extend(direct.iter().map(|&parent| (parent, false)));
            entry.insert((declaration, direct));
        }
    }
    let mut rungs = roots
        .iter()
        .map(|&root| (root, 0u32))
        .collect::<crate::fx_hash::HashMap<_, _>>();
    let mut ordered = postorder
        .into_iter()
        .rev()
        .filter_map(|current| {
            let (declaration, direct) = declarations.remove(&current)?;
            let rung = rungs.get(&current).copied().unwrap_or(0);
            for parent in direct {
                let universal =
                    parent.non_null().kotlin_class_internal() == Some(crate::types::wk::any());
                rungs
                    .entry(parent)
                    .and_modify(|listed: &mut u32| {
                        *listed = if universal && any == AnyRung::Nearest {
                            (*listed).min(rung + 1)
                        } else {
                            (*listed).max(rung + 1)
                        };
                    })
                    .or_insert(rung + 1);
            }
            Some((current, rung, declaration))
        })
        .collect::<Vec<_>>();
    ordered.sort_by_key(|&(_, rung, _)| rung);
    ordered
}

/// Applied semantic hierarchy in breadth-first order. Providers expose only direct declarations;
/// core owns the transitive walk and generic substitution for every declaration origin.
pub(crate) fn applied_hierarchy(source: &dyn SymbolSource, root: Ty) -> Vec<(TypeName, Ty, usize)> {
    // A function type is an instance of its `FunctionN` classifier, which is where its hierarchy
    // starts; a type with no classifier would otherwise have no hierarchy at all.
    let root = crate::libraries::function_classifiers::supertype_classifier(root);
    crate::assignable::applied_hierarchy_through(root, |_, applied| {
        direct_supertypes(source, applied)
    })
}

/// Ordered non-interface superclass chain of `root`, nearest superclass first, stopping before
/// `kotlin/Any` / `java/lang/Object` / `TypeName::ROOT` or on any cycle.
///
/// Interfaces have no inherited superclass bridge chain and return empty. Every source/dependency
/// hierarchy walk shares this single traversal rule.
pub(crate) fn superclass_chain_through(
    root: TypeName,
    mut is_interface: impl FnMut(TypeName) -> bool,
    mut direct_supertypes: impl FnMut(TypeName) -> Vec<TypeName>,
) -> Vec<TypeName> {
    if is_interface(root) {
        return Vec::new();
    }
    let any = crate::types::wk::any();
    let object = crate::types::wk::java_object();
    let mut seen = crate::fx_hash::HashSet::default();
    seen.insert(root);
    let mut current = root;
    let mut chain = Vec::new();
    while let Some(superclass) = direct_supertypes(current)
        .into_iter()
        .find(|&sup| sup != any && sup != object && sup != TypeName::ROOT && !is_interface(sup))
        .filter(|&sc| seen.insert(sc))
    {
        chain.push(superclass);
        current = superclass;
    }
    chain
}

/// Ordered non-interface superclass chain of `root` over a unified [`SymbolSource`].
pub(crate) fn superclass_chain(source: &dyn SymbolSource, root: TypeName) -> Vec<TypeName> {
    superclass_chain_through(
        root,
        |owner| source.classifier(owner).is_some_and(|c| c.is_interface()),
        |owner| {
            source
                .classifier(owner)
                .map(|c| c.supertypes.iter().collect())
                .unwrap_or_default()
        },
    )
}

/// The type a cast target denotes when it resolves to a generic classifier with no arguments
/// (`g as? Auto`): it takes them from the operand's type, as a type test does. `Gen<*>` casts to
/// `Auto<*>`, `Gen<String>` to `Auto<String>`. The decision is made on the resolved target, so an
/// alias with a fixed application stays as written and a type parameter or any other target is
/// already complete, and its operand is never asked for. The operand's type arguments are read,
/// not written: a capture among them is the projection it was made from.
pub(crate) fn bare_cast_target<E>(
    source: &dyn SymbolSource,
    target: Ty,
    operand: impl FnOnce() -> Result<Ty, E>,
) -> Result<Ty, E> {
    let classifier = target.non_null();
    let takes_arguments = classifier.type_args().is_empty()
        && !classifier.is_ty_param()
        && classifier
            .kotlin_class_internal()
            .and_then(|name| source.classifier(name))
            .is_some_and(|declaration| !declaration.type_params.is_empty());
    if !takes_arguments {
        return Ok(target);
    }
    let operand = operand()?.approximate_captures();
    if operand.contains_error() {
        return Ok(target);
    }
    let applied = apply_subtype_arguments_from_supertype(source, classifier, operand.non_null());
    Ok(if target.is_nullable() {
        Ty::nullable(applied)
    } else {
        applied
    })
}

/// Apply a runtime subtype named without source arguments to the generic arguments already known on
/// one of its supertypes. A typealias can expand that bare spelling to a star-applied semantic type,
/// so callers decide from syntax whether contextual recovery is allowed; this operation derives the
/// subtype application from its declaration regardless of that default expansion. A smart cast from
/// `Opt<T>` or `Opt<T>?` to source spelling `Sm` denotes `Sm<T>` when `Sm<X> : Opt<X>`; keeping `Sm`
/// raw would erase reads of `Sm.value` to `Any`. Nullability is not another instantiation.
pub(crate) fn apply_subtype_arguments_from_supertype(
    source: &dyn SymbolSource,
    subtype: Ty,
    supertype: Ty,
) -> Ty {
    // An intersection supplies the arguments through whichever of its components is a supertype
    // of `subtype`'s classifier; the first component that applies them decides.
    if let TyKind::Intersection(parts) = supertype.non_null().kind() {
        return parts
            .iter()
            .copied()
            .map(|part| apply_subtype_arguments_from_supertype(source, subtype, part))
            .find(|applied| *applied != subtype)
            .unwrap_or(subtype);
    }
    // `type_args` does not look through `Nullable`, so a subject `Base<T>?` would otherwise
    // contribute no arguments and leave the nested class's own parameters in place.
    let supertype = supertype.non_null();
    if supertype.type_args().is_empty() {
        return subtype;
    }
    let Some(subtype_name) = subtype.kotlin_class_internal() else {
        return subtype;
    };
    let Some(classifier) = source.classifier(subtype_name) else {
        return subtype;
    };
    if classifier.type_params.is_empty() {
        return subtype;
    }
    // Stand-ins no source parameter can spell: the supertype may be written in terms of
    // `subtype`'s own formals (`c is Sub` inside `Sub<T>`, where `c: Base<T>`), and those are
    // arguments to take, not formals still unbound.
    let formals = (0..classifier.type_params.len())
        .map(|index| format!("#{index}"))
        .collect::<Vec<_>>();
    let symbolic_args = formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            Ty::ty_param(
                formal,
                classifier
                    .type_param_bounds
                    .get(index)
                    .and_then(|bounds| bounds.first())
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any"))),
            )
        })
        .collect::<Vec<_>>();
    let symbolic_subtype = Ty::obj_args_name(subtype_name, &symbolic_args);
    let Some(applied_supertype) = receiver_hierarchy(source, symbolic_subtype)
        .into_iter()
        .map(|(candidate, _)| candidate)
        .find(|candidate| candidate.kotlin_class_internal() == supertype.kotlin_class_internal())
    else {
        return subtype;
    };
    let mut bindings = GSigBinds::default();
    unify_ty_from_symbols(source, applied_supertype, supertype, &mut bindings);
    let arguments = symbolic_args
        .iter()
        .map(|argument| ty_subst_keep_unbound(*argument, &bindings))
        .collect::<Vec<_>>();
    let formals = crate::types::TyParamName::all(&formals);
    if arguments.iter().zip(&formals).all(
        |(argument, formal)| !matches!(argument.kind(), TyKind::TyParam(identity, _) | TyKind::Var(identity, _) if identity == *formal),
    ) {
        Ty::obj_args_name(subtype_name, &arguments)
    } else {
        subtype
    }
}

/// The direct supertypes of `ty` as `classifier` declares them, applied to `ty`'s arguments. The
/// supertypes of a Java raw type are raw: `Child extends Parent<C>` read raw is `Parent` raw over
/// `C`'s erasure, and a supertype argument that is not one of `Child`'s formals erases `Parent`
/// to its own raw application.
pub(crate) fn projected_supertypes(
    source: &(impl SymbolSource + ?Sized),
    classifier: &crate::libraries::LibraryType,
    ty: Ty,
) -> Vec<Ty> {
    crate::assignable::classifier_supertypes(classifier, ty, &|owner| {
        source.classifier(owner).map(|shape| {
            (
                shape.type_params().clone(),
                shape.type_param_bounds().clone(),
            )
        })
    })
}

/// The nearest companion instance contributed by a classifier receiver tower. Kotlin constructor
/// headers are static contexts: `this` denotes the constructed classifier's companion, or the first
/// companion on its superclass chain when that classifier has none (`EnumType` reaches
/// `kotlin.Enum.Companion`). Providers supply the companion declaration; core owns the hierarchy
/// walk and returns its semantic classifier identity without deriving target storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClassifierCompanionInstance {
    pub companion: TypeName,
}

pub(crate) fn classifier_companion_instance(
    source: &dyn SymbolSource,
    receiver: Ty,
) -> Option<ClassifierCompanionInstance> {
    let mut queue = std::collections::VecDeque::from([receiver]);
    let mut seen = crate::fx_hash::HashSet::default();
    while let Some(current) = queue.pop_front() {
        let Some(owner) = current.kotlin_class_internal() else {
            continue;
        };
        if !seen.insert(owner) {
            continue;
        }
        let classifier = source.classifier(owner)?;
        if let Some((_, companion)) = &classifier.companion_object {
            return Some(ClassifierCompanionInstance {
                companion: *companion,
            });
        }
        queue.extend(direct_supertypes(source, current));
    }
    None
}

/// Value receiver denoted by a classifier in expression/call position. An object denotes itself; a
/// class with a companion denotes that nested object. Absence means the classifier has no value facet.
pub(crate) fn classifier_value_receiver(
    source: &dyn SymbolSource,
    classifier: TypeName,
) -> Option<Ty> {
    let shape = source.classifier(classifier)?;
    if shape.is_object() {
        Some(Ty::obj_name(classifier))
    } else {
        shape
            .companion_object
            .as_ref()
            .map(|(_, companion)| Ty::obj_name(*companion))
    }
}

/// Components of an intersection receiver. Member and supertype walks union these into the
/// ordinary candidate list; the intersection itself has no classifier identity.
pub(crate) fn intersection_components(ty: Ty) -> Option<&'static [Ty]> {
    match ty.non_null().kind() {
        TyKind::Intersection(parts) => Some(parts.as_slice()),
        _ => None,
    }
}

/// `actual` seen as its supertype whose classifier is `owner`, with that supertype's arguments. A
/// function type has no classifier of its own: it reaches `owner` through its `FunctionN`
/// classifier, so `() -> Unit` is `Function<Unit>`.
pub(super) fn supertype_with_classifier(
    source: &dyn SymbolSource,
    actual: Ty,
    owner: TypeName,
) -> Option<Ty> {
    let roots = match actual.kind() {
        TyKind::Obj(found, _) if found == owner => return Some(actual),
        TyKind::Obj(_, _) => vec![actual],
        TyKind::Fun(_) => direct_supertypes(source, actual),
        _ => return None,
    };
    roots
        .into_iter()
        .flat_map(|root| receiver_hierarchy(source, root))
        .map(|(ty, _)| ty)
        .find(|ty| ty.obj_internal() == Some(owner))
}

impl super::SymbolResolver<'_> {
    /// Whether kotlinc's assignment plugin turns an assignment to a `val` of type `ty` into a call
    /// of `assign`: the class of `ty`, or one of its supertypes, carries one of the compilation's
    /// assignment annotations.
    pub(crate) fn supports_assignment_overloading(&self, ty: Ty) -> bool {
        let annotations = &self.src.annotation_conventions().assignment;
        !annotations.is_empty()
            && receiver_hierarchy(&self.src, ty.non_null())
                .into_iter()
                .filter_map(|(applied, _)| self.src.classifier(applied.obj_internal()?))
                .any(|classifier| {
                    classifier
                        .annotations
                        .iter()
                        .any(|annotation| annotations.contains(&annotation.annotation))
                })
    }
}

pub(super) fn receiver_hierarchy(source: &dyn SymbolSource, receiver: Ty) -> Vec<(Ty, u32)> {
    let mut queue = std::collections::VecDeque::from([(receiver, 0)]);
    let mut seen = crate::fx_hash::HashSet::default();
    let mut hierarchy = Vec::new();
    while let Some((current, depth)) = queue.pop_front() {
        if let Some(parts) = intersection_components(current) {
            queue.extend(parts.iter().copied().map(|part| (part, depth)));
            continue;
        }
        let Some(internal) = current.kotlin_class_internal() else {
            continue;
        };
        if !seen.insert(internal) {
            continue;
        }
        hierarchy.push((current, depth));
        queue.extend(
            direct_supertypes(source, current)
                .into_iter()
                .map(|supertype| (supertype, depth + 1)),
        );
    }
    hierarchy
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assignable::{is_assignable, is_subtype, TyCtx};
    use crate::libraries::{function_classifiers, Callables, LibraryType, ResolvedSymbols};
    use crate::symbol_resolver::SourceOracle;
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::{type_name, TypeParameters};
    use std::cell::Cell;
    use std::sync::Arc;

    #[test]
    fn a_classifier_without_templates_projects_its_supertype_names() {
        let mut classifier = LibraryType::declaration_header();
        classifier.supertypes = vec!["kotlin/Any".to_string()].into();
        classifier.type_parameters =
            TypeParameters::invariant(vec!["T".to_string()], vec![vec![Ty::obj("kotlin/Any")]]);
        let applied = Ty::obj_args("sample/Box", &[Ty::String]);

        assert_eq!(
            crate::assignable::classifier_supertypes(&classifier, applied, &|_| None),
            vec![Ty::obj("kotlin/Any")]
        );
    }

    #[test]
    fn an_applied_nullable_argument_survives_supertype_projection() {
        let any = Ty::obj("kotlin/Any");
        let mut classifier = LibraryType::declaration_header();
        classifier.type_parameters = TypeParameters::invariant(
            vec!["K".to_string(), "V".to_string()],
            vec![vec![any], vec![any]],
        );
        classifier.supertype_templates = vec![Ty::obj_args(
            "java/util/Map",
            &[Ty::ty_param("K", any), Ty::ty_param("V", any)],
        )];
        let applied = Ty::obj_args("java/util/HashMap", &[Ty::String, Ty::nullable(any)]);

        assert_eq!(
            crate::assignable::classifier_supertypes(&classifier, applied, &|_| None),
            vec![Ty::obj_args(
                "java/util/Map",
                &[Ty::String, Ty::nullable(any)]
            )]
        );
    }

    #[test]
    fn a_missing_type_argument_projects_as_any() {
        let any = Ty::obj("kotlin/Any");
        let mut classifier = LibraryType::declaration_header();
        classifier.type_parameters =
            TypeParameters::invariant(vec!["T".to_string()], vec![vec![any]]);
        classifier.supertype_templates = vec![Ty::obj_args(
            "kotlin/collections/List",
            &[Ty::ty_param("T", any)],
        )];

        assert_eq!(
            crate::assignable::classifier_supertypes(&classifier, Ty::obj("sample/Raw"), &|_| None,),
            vec![Ty::obj_args("kotlin/collections/List", &[any])]
        );
    }

    struct OneClassifier {
        queries: Cell<usize>,
        classifier: Arc<LibraryType>,
    }

    impl SymbolSource for OneClassifier {
        fn symbols(
            &self,
            _namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            self.queries.set(self.queries.get() + 1);
            if name != "CacheProbe" {
                return std::sync::Arc::new(ResolvedSymbols::default());
            }
            std::sync::Arc::new(ResolvedSymbols {
                classifier_name: Some(crate::types::type_name("sample/CacheProbe")),
                classifier: Some(Arc::clone(&self.classifier)),
                ..ResolvedSymbols::default()
            })
        }
    }

    fn probe(parent: &str) -> (OneClassifier, Ty) {
        let mut classifier = LibraryType::declaration_header();
        classifier.supertypes = vec![parent.to_string()].into();
        (
            OneClassifier {
                queries: Cell::new(0),
                classifier: Arc::new(classifier),
            },
            Ty::obj("sample/CacheProbe"),
        )
    }

    #[test]
    fn applied_supertype_projections_belong_to_one_source_view() {
        use crate::symbol_source::{CachedCompositeSource, SymbolQueryCache};

        let (common, ty) = probe("kotlin/Any");
        let (platform, _) = probe("kotlin/Number");
        let common_cache = SymbolQueryCache::default();
        let platform_cache = SymbolQueryCache::default();
        let common_view = CachedCompositeSource::new(vec![&common], &common_cache);
        let platform_view = CachedCompositeSource::new(vec![&platform], &platform_cache);

        for _ in 0..2 {
            assert_eq!(direct_supertypes(&common_view, ty), [Ty::obj("kotlin/Any")]);
            assert_eq!(
                direct_supertypes(&platform_view, ty),
                [Ty::obj("kotlin/Number")]
            );
        }
        assert_eq!(common.queries.get(), 1);
        assert_eq!(platform.queries.get(), 1);
    }

    #[test]
    fn an_absent_classifier_is_looked_up_again() {
        use crate::symbol_source::{CachedCompositeSource, SymbolQueryCache};

        let (source, _) = probe("kotlin/Any");
        let cache = SymbolQueryCache::default();
        let view = CachedCompositeSource::new(vec![&source], &cache);
        let absent = Ty::obj("sample/Absent");
        assert!(direct_supertypes(&view, absent).is_empty());
        assert_eq!(source.queries.get(), 1);
        assert!(direct_supertypes(&view, absent).is_empty());
        assert_eq!(source.queries.get(), 2);
    }

    struct FunctionClassifiers;

    impl SymbolSource for FunctionClassifiers {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            let identity = namespace.existing_classifier(name);
            let classifier = identity.and_then(|identity| {
                if identity == type_name("sample/IndirectCallable") {
                    let mut declaration = LibraryType::declaration_header();
                    declaration.supertypes = vec![type_name("sample/DeclaredCallable")].into();
                    return Some(Arc::new(declaration));
                }
                if identity == type_name("sample/DeclaredCallable") {
                    let mut declaration = LibraryType::declaration_header();
                    declaration.supertypes = vec![type_name("kotlin/Function1")].into();
                    declaration.supertype_templates =
                        vec![Ty::obj_args("kotlin/Function1", &[Ty::Int, Ty::Int])];
                    return Some(Arc::new(declaration));
                }
                if identity == type_name("sample/Sam") {
                    let mut declaration = LibraryType::declaration_header();
                    declaration.callable_signature = Some(Ty::fun(vec![Ty::Int], Ty::Int));
                    return Some(Arc::new(declaration));
                }
                function_classifiers::classifier(identity).map(function_classifiers::synthetic)
            });
            std::sync::Arc::new(ResolvedSymbols {
                companion_extensions: crate::libraries::Callables::None,
                builtin_classifier: false,
                classifier_name: classifier.as_ref().and(identity),
                classifier_declaration: classifier
                    .as_ref()
                    .and(identity)
                    .map(crate::libraries::ClassifierDeclaration::Ordinary),
                classifier,
                callables: Callables::None,
                importable_declaration: false,
            })
        }
    }

    fn is_function_subtype(actual: Ty, expected: Ty) -> bool {
        is_subtype(
            &TyCtx::new(),
            &SourceOracle(&FunctionClassifiers),
            actual,
            expected,
        )
    }

    fn admits(actual: Ty, expected: Ty) -> bool {
        is_assignable(
            &TyCtx::new(),
            &SourceOracle(&FunctionClassifiers),
            actual,
            expected,
        )
    }

    #[track_caller]
    fn assert_admits(actual: Ty, expected: Ty) {
        assert!(is_function_subtype(actual, expected));
        assert!(admits(actual, expected));
    }

    #[track_caller]
    fn assert_rejects(actual: Ty, expected: Ty) {
        assert!(!is_function_subtype(actual, expected));
        assert!(!admits(actual, expected));
    }

    #[test]
    fn function_type_is_its_function_classifier_and_function() {
        let value = Ty::fun(Vec::new(), Ty::String);
        let supertypes = direct_supertypes(&FunctionClassifiers, value);
        assert_eq!(
            supertypes,
            vec![Ty::obj_args("kotlin/Function0", &[Ty::String])]
        );
        let extension = Ty::fun_with_shape(vec![Ty::String, Ty::Int], Ty::Boolean, 0, true, false);
        assert_eq!(
            direct_supertypes(&FunctionClassifiers, extension)[0],
            Ty::obj_args("kotlin/Function2", &[Ty::String, Ty::Int, Ty::Boolean])
        );
        let suspended = Ty::fun_suspend(Vec::new(), Ty::String);
        assert_eq!(
            direct_supertypes(&FunctionClassifiers, suspended)[0],
            Ty::obj_args("kotlin/coroutines/SuspendFunction0", &[Ty::String])
        );
    }

    #[test]
    fn function_value_is_assignable_to_its_function_classifier() {
        let value = Ty::fun(Vec::new(), Ty::String);
        assert_admits(value, Ty::obj_args("kotlin/Function0", &[Ty::String]));
        assert_admits(
            value,
            Ty::obj_args("kotlin/Function0", &[Ty::obj("kotlin/Any")]),
        );
        assert_admits(
            value,
            Ty::obj_args(
                "kotlin/Function0",
                &[Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))],
            ),
        );
        assert_rejects(value, Ty::obj_args("kotlin/Function0", &[Ty::Int]));
        assert_rejects(
            Ty::fun_suspend(Vec::new(), Ty::String),
            Ty::obj_args("kotlin/Function0", &[Ty::String]),
        );
        assert_admits(
            Ty::fun_suspend(Vec::new(), Ty::String),
            Ty::obj_args("kotlin/coroutines/SuspendFunction0", &[Ty::String]),
        );
        assert_admits(value, Ty::obj_args("kotlin/Function", &[Ty::String]));
    }

    #[test]
    fn nominal_function_values_reach_their_declared_function_type() {
        assert_admits(
            Ty::obj_args("kotlin/Function1", &[Ty::String, Ty::Int]),
            Ty::fun(vec![Ty::String], Ty::Int),
        );
        assert_admits(
            Ty::obj_args("kotlin/reflect/KFunction1", &[Ty::Int, Ty::String]),
            Ty::fun(vec![Ty::Int], Ty::String),
        );
        assert_admits(
            Ty::obj_args("kotlin/reflect/KFunction0", &[Ty::String]),
            Ty::fun(Vec::new(), Ty::String),
        );
        assert_admits(
            Ty::obj("sample/IndirectCallable"),
            Ty::fun(vec![Ty::Int], Ty::Int),
        );
    }

    #[test]
    fn nominal_function_subtyping_retains_declared_parameter_and_result_variance() {
        let any = Ty::obj("kotlin/Any");
        assert_admits(
            Ty::obj_args("kotlin/reflect/KFunction1", &[any, Ty::Int]),
            Ty::fun(vec![Ty::String], Ty::Int),
        );
        assert_rejects(
            Ty::obj_args("kotlin/reflect/KFunction1", &[Ty::String, Ty::Int]),
            Ty::fun(vec![any], Ty::Int),
        );
        assert_admits(
            Ty::obj_args("kotlin/reflect/KFunction1", &[Ty::Int, Ty::String]),
            Ty::fun(vec![Ty::Int], any),
        );
        assert_rejects(
            Ty::obj_args("kotlin/reflect/KFunction1", &[Ty::Int, any]),
            Ty::fun(vec![Ty::Int], Ty::String),
        );
    }

    #[test]
    fn nominal_function_subtyping_preserves_arity_nullability_and_suspend_kind() {
        let reference = Ty::obj_args("kotlin/reflect/KFunction1", &[Ty::Int, Ty::String]);
        let function = Ty::fun(vec![Ty::Int], Ty::String);
        assert_rejects(reference, Ty::fun(Vec::new(), Ty::String));
        assert_rejects(Ty::nullable(reference), function);
        assert_admits(Ty::nullable(reference), Ty::nullable(function));
        assert!(!is_function_subtype(
            reference,
            Ty::fun_suspend(vec![Ty::Int], Ty::String),
        ));
        assert!(admits(
            reference,
            Ty::fun_suspend(vec![Ty::Int], Ty::String),
        ));
        let suspended = Ty::obj_args("kotlin/reflect/KSuspendFunction1", &[Ty::Int, Ty::String]);
        assert_rejects(suspended, function);
        assert_admits(suspended, Ty::fun_suspend(vec![Ty::Int], Ty::String));
    }

    #[test]
    fn nominal_function_subtyping_requires_declared_function_inheritance() {
        let function = Ty::fun(vec![Ty::Int], Ty::Int);
        assert_rejects(Ty::obj("sample/Sam"), function);
        assert_rejects(
            Ty::obj_args("sample/Function1", &[Ty::Int, Ty::Int]),
            function,
        );
    }

    #[test]
    fn superclass_chain_skips_interfaces_root_any_and_stops_on_cycles() {
        let leaf = TypeName::from("p/Leaf");
        let iface = TypeName::from("p/Iface");
        let java_mid = TypeName::from("p/JavaMid");
        let kt_base = TypeName::from("p/KtBase");
        let any = crate::types::wk::any();
        let is_iface = |name| name == iface;
        let parents = |name: TypeName| match () {
            _ if name == leaf => vec![iface, java_mid],
            _ if name == java_mid => vec![kt_base, iface],
            _ if name == kt_base => vec![any],
            _ => Vec::new(),
        };
        assert_eq!(
            superclass_chain_through(leaf, is_iface, parents),
            vec![java_mid, kt_base]
        );
        assert!(superclass_chain_through(iface, is_iface, parents).is_empty());

        let cyc_a = TypeName::from("p/A");
        let cyc_b = TypeName::from("p/B");
        assert_eq!(
            superclass_chain_through(
                cyc_a,
                |_| false,
                |name| {
                    if name == cyc_a {
                        vec![cyc_b]
                    } else if name == cyc_b {
                        vec![cyc_a]
                    } else {
                        Vec::new()
                    }
                }
            ),
            vec![cyc_b]
        );
    }
}
