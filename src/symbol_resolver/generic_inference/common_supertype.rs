//! Common supertype of inferred lower bounds.
//!
//! Kotlin does not erase `Inv<A>` and `Inv<B>` to a raw `Inv` or to `Any`. The classifier stays,
//! and each type argument is joined by its variance: a covariant argument joins directly, and an
//! invariant argument becomes an out-projection of that join (a captured `out` type). Unrelated
//! classifiers join at every most-specific shared supertype, which is an intersection when more
//! than one remains (`A : X, Y` and `B : X, Y` join at `X & Y`).

use crate::fx_hash::HashSet;
use std::collections::VecDeque;

use super::super::hierarchy_projection::{direct_supertypes, intersection_components};
use super::super::SourceOracle;
use super::classifier_application_join::{join_classifier_applications, ClassifierJoinFailure};
use crate::symbol_source::SymbolSource;
use crate::types::{Ty, TyKind, TypeName, TypeVariance};

pub(crate) fn common_super_types(source: &dyn SymbolSource, bounds: &[Ty]) -> Ty {
    CommonSupertypeSolver::new(source).common(bounds)
}

struct CommonSupertypeSolver<'a> {
    source: &'a dyn SymbolSource,
    active: Vec<(bool, Vec<Ty>)>,
    active_classifiers: Vec<(TypeName, usize)>,
    completed: Vec<(bool, Vec<Ty>, Ty)>,
    invalid_classifier_shape: bool,
}

impl<'a> CommonSupertypeSolver<'a> {
    fn new(source: &'a dyn SymbolSource) -> Self {
        Self {
            source,
            active: Vec::new(),
            active_classifiers: Vec::new(),
            completed: Vec::new(),
            invalid_classifier_shape: false,
        }
    }

    fn common(&mut self, bounds: &[Ty]) -> Ty {
        let result = self
            .common_at(bounds)
            .unwrap_or_else(|| Ty::obj_name(crate::types::wk::any()));
        // A flexible bound makes the join flexible, as kotlinc's does: the lower bound is the
        // common supertype of the lower faces and the upper bound that of the upper faces, which
        // is nullable unless a bound is itself nullable. `StringBuilder!` and `Unit` join at
        // `Any!`, so nothing committed to it is checked for `null` where it is produced.
        let result = if matches!(result.kind(), TyKind::Obj(..))
            && bounds.iter().any(|bound| bound.is_platform_nullable())
        {
            Ty::platform_nullable(result)
        } else {
            result
        };
        if self.invalid_classifier_shape {
            Ty::Error
        } else {
            result
        }
    }

    /// Join one unordered constraint set. Returning `None` means this exact join is already active:
    /// the classifier candidate that led back to it is recursive and must not participate in this
    /// round. Other shared classifiers still compete, and `Any` remains the sound result when no
    /// acyclic candidate exists.
    fn common_at(&mut self, bounds: &[Ty]) -> Option<Ty> {
        let nullable = bounds.iter().any(|bound| bound.is_nullable());
        // A type parameter whose upper bound admits `null` may be instantiated with a nullable
        // type, so a join that approximates past it to a shared supertype is nullable:
        // `listOf(t, Sub())` for `T : Base?` is `List<Base?>`. A join whose result is such a
        // parameter itself (`T` with `Nothing`, or `T` with `T`) keeps that bare parameter.
        let past_nullable_parameter = bounds.iter().any(|bound| admits_null_through_bound(*bound));
        let preserve_nullability = |result: Ty| {
            if result != Ty::Error
                && (nullable || (past_nullable_parameter && !admits_null_through_bound(result)))
            {
                Ty::nullable(result)
            } else {
                result
            }
        };
        let mut key = Vec::<Ty>::with_capacity(bounds.len());
        for bound in bounds.iter().copied().map(Ty::non_null) {
            // `Nothing` is the bottom type, so it cannot widen a lower-bound join. This is
            // particularly visible through covariant producers: `emptySet()` contributes
            // `Set<Nothing>`, which joined with `Set<String>` remains `Set<String>`.
            if bound == Ty::Nothing {
                continue;
            }
            // Bounds that are equal types (each a subtype of the other) are one bound, and the
            // first one stands for them, as kotlinc's common supertype keeps the first of equal
            // types: `MutableList<J>` then `MutableList<J!>` join at `MutableList<J>`, and the
            // reverse order at `MutableList<J!>`.
            if !key.iter().any(|known| self.equal_types(*known, bound)) {
                key.push(bound);
            }
        }
        let Some((&first, rest)) = key.split_first() else {
            return Some(preserve_nullability(Ty::Nothing));
        };
        if rest.iter().all(|bound| *bound == first) {
            // One classifier joined with its own `(Mutable)` interval keeps the interval: the lower
            // faces agree and the read-only upper face bounds both.
            let flexible = Ty::mutability_flexible(first);
            let first = if bounds
                .iter()
                .any(|bound| bound.non_null_keeping_mutability() == flexible)
            {
                flexible
            } else {
                first
            };
            return Some(preserve_nullability(first));
        }
        if let Some((_, _, result)) = self.completed.iter().find(|(known_nullable, known, _)| {
            *known_nullable == nullable && same_bound_set(known, &key)
        }) {
            return Some(*result);
        }
        if self.active.iter().any(|(known_nullable, active)| {
            *known_nullable == nullable && same_bound_set(active, &key)
        }) {
            return None;
        }
        self.active.push((nullable, key.clone()));
        let result = preserve_nullability(self.common_active(&key));
        self.active.pop();
        self.completed.push((nullable, key, result));
        Some(result)
    }

    /// Kotlin's type equality: each type is a subtype of the other. A type that mentions an
    /// unresolved type is equal only to itself, so an error never absorbs a real bound.
    fn equal_types(&self, left: Ty, right: Ty) -> bool {
        if left == right {
            return true;
        }
        if left.contains_error() || right.contains_error() {
            return false;
        }
        let oracle = SourceOracle(self.source);
        let context = crate::assignable::TyCtx::new();
        crate::assignable::is_assignable(&context, &oracle, left, right)
            && crate::assignable::is_assignable(&context, &oracle, right, left)
    }

    fn common_active(&mut self, bounds: &[Ty]) -> Ty {
        let Some((&first, rest)) = bounds.split_first() else {
            return Ty::obj_name(crate::types::wk::any());
        };
        if rest.iter().all(|bound| *bound == first) {
            return first;
        }
        let oracle = SourceOracle(self.source);
        let context = crate::assignable::TyCtx::new();
        let closures = bounds
            .iter()
            .map(|bound| closure(self.source, *bound))
            .collect::<Vec<_>>();
        let mut classifiers = Vec::new();
        for candidate in &closures[0] {
            let TyKind::Obj(classifier, arguments) = candidate.kind() else {
                continue;
            };
            if !classifiers.contains(&(classifier, arguments.len()))
                && closures.iter().skip(1).all(|types| {
                    types.iter().any(|ty| {
                        matches!(ty.kind(), TyKind::Obj(name, args)
                        if name == classifier && args.len() == arguments.len())
                    })
                })
            {
                classifiers.push((classifier, arguments.len()));
            }
        }

        // Several incomparable most-specific classifiers join at their intersection, at the top
        // level as in a nested argument (`Inv<A>` plus `Inv<B>` is `Inv<out (X & Y)>`).
        let dominated_owners = classifiers
            .iter()
            .flat_map(|(owner, _)| {
                closure(self.source, Ty::obj_name(*owner))
                    .into_iter()
                    .skip(1)
            })
            .filter_map(Ty::obj_internal)
            .collect::<HashSet<_>>();
        classifiers.retain(|(owner, _)| !dominated_owners.contains(owner));

        let mut candidates = Vec::new();
        for (classifier, arity) in classifiers {
            let matching = closures
            .iter()
            .map(|types| {
                types
                    .iter()
                    .copied()
                    .filter(|ty| matches!(ty.kind(), TyKind::Obj(name, args) if name == classifier && args.len() == arity))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
            self.collect_classifier_combinations(
                classifier,
                &matching,
                0,
                &mut Vec::new(),
                &mut candidates,
            );
        }
        let mut most_specific = Vec::new();
        for index in 0..candidates.len() {
            let candidate = candidates[index];
            let dominated = candidates.iter().any(|other| {
                other != &candidate
                    && crate::assignable::is_assignable(&context, &oracle, *other, candidate)
                    && !crate::assignable::is_assignable(&context, &oracle, candidate, *other)
            });
            if !dominated {
                most_specific.push(candidate);
            }
        }
        match most_specific.as_slice() {
            [] => Ty::obj("kotlin/Any"),
            [one] => *one,
            many => Ty::intersection(many),
        }
    }

    fn collect_classifier_combinations(
        &mut self,
        classifier: TypeName,
        matching: &[Vec<Ty>],
        index: usize,
        selected: &mut Vec<Ty>,
        candidates: &mut Vec<Ty>,
    ) {
        if index == matching.len() {
            if let Some(combined) = self.combine_classifier(classifier, selected) {
                if !candidates.contains(&combined) {
                    candidates.push(combined);
                }
            }
            return;
        }
        for ty in &matching[index] {
            selected.push(*ty);
            self.collect_classifier_combinations(
                classifier,
                matching,
                index + 1,
                selected,
                candidates,
            );
            selected.pop();
        }
    }

    fn combine_classifier(&mut self, classifier: TypeName, types: &[Ty]) -> Option<Ty> {
        let size = types.iter().copied().map(type_size).sum();
        if self
            .active_classifiers
            .iter()
            .any(|(active, active_size)| *active == classifier && size >= *active_size)
        {
            return None;
        }
        self.active_classifiers.push((classifier, size));
        let result = self.combine_classifier_inner(classifier, types);
        self.active_classifiers.pop();
        result
    }

    fn combine_classifier_inner(&mut self, classifier: TypeName, types: &[Ty]) -> Option<Ty> {
        let source = self.source;
        let oracle = SourceOracle(source);
        match join_classifier_applications(source, &oracle, classifier, types, &mut |arguments| {
            self.common_at(arguments)
        }) {
            Ok(joined) => Some(joined),
            Err(ClassifierJoinFailure::UnknownShape) => {
                self.invalid_classifier_shape = true;
                None
            }
            Err(ClassifierJoinFailure::Declined) => None,
        }
    }
}

fn type_size(ty: Ty) -> usize {
    match ty.kind() {
        TyKind::Obj(_, arguments) => 1 + arguments.iter().copied().map(type_size).sum::<usize>(),
        TyKind::Fun(signature) => {
            1 + signature
                .params
                .iter()
                .copied()
                .map(type_size)
                .sum::<usize>()
                + type_size(signature.ret)
        }
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::DefinitelyNotNull(inner) => 1 + type_size(inner),
        TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => 1 + type_size(bound),
        TyKind::Intersection(parts) => 1 + parts.iter().copied().map(type_size).sum::<usize>(),
        _ => 1,
    }
}

fn same_bound_set(left: &[Ty], right: &[Ty]) -> bool {
    left.len() == right.len() && left.iter().all(|bound| right.contains(bound))
}

/// The declarations a reified type argument is approximated against: each classifier's direct
/// supertypes and the declaration-site variance of each of its type parameters. `None` means the
/// declaration is missing, which is not evidence of any hierarchy or variance.
pub(crate) struct ReifiedDeclarations<'a> {
    pub(crate) direct_supertypes: &'a dyn Fn(TypeName) -> Option<Vec<TypeName>>,
    pub(crate) variance_at: &'a dyn Fn(TypeName, usize) -> Option<TypeVariance>,
}

/// The type a reified operation records. An intersection is not a runtime type, so kotlinc
/// approximates every intersection in the argument by the position it occupies:
///
/// - Where a supertype is wanted (the top level, a covariant argument, an `out` projection), an
///   intersection whose components are all resolved classifiers becomes their single common
///   supertype: `Any` when they share none, that shared classifier when they do. An invariant
///   argument that changed becomes an `out` projection of it (`Inv<A & B>` reifies as
///   `Inv<out Any>`).
/// - Where a subtype is wanted (a contravariant argument, an `in` projection), an intersection
///   becomes `Nothing` (`In<A & B>` reifies as `In<Nothing>`).
///
/// An unresolved component or an undeclared variance keeps the checked type: a missing declaration
/// is not evidence that the components meet only at `Any`.
pub(crate) fn reified_runtime_type(ty: Ty, declarations: &ReifiedDeclarations<'_>) -> Ty {
    approximate_to_super(
        ty,
        &Approximation {
            declarations,
            join: None,
        },
    )
}

type SemanticJoin<'a> = &'a dyn Fn(&[Ty]) -> Option<Ty>;

/// How an intersection is approximated where a supertype is wanted. A reified runtime type keeps
/// only the components' single shared classifier; a published declaration type takes `join`, the
/// components' semantic common supertype with its applied type arguments.
struct Approximation<'a, 'b> {
    declarations: &'a ReifiedDeclarations<'b>,
    join: Option<SemanticJoin<'a>>,
}

fn approximate_to_super(ty: Ty, approximation: &Approximation<'_, '_>) -> Ty {
    let nullable = ty.is_nullable();
    let inner = ty.non_null().projection_read_ty().non_null();
    if !matches!(inner.kind(), TyKind::Intersection(_)) {
        return reified_approximation(ty, true, approximation);
    }
    let approximated = reified_approximation(inner, true, approximation);
    if approximated == inner {
        ty
    } else if nullable {
        Ty::nullable(approximated)
    } else {
        approximated
    }
}

/// The type an inferred declaration publishes. kotlinc approximates every intersection in it the
/// way it approximates a reified argument, against the declarations `source` provides:
/// `val marker get() = choose("text", 1)` publishes `Any`, and `val list = listOf(1, "a")`
/// publishes `List<Any>`. A local variable keeps its intersection.
pub(crate) fn published_declaration_type(source: &dyn SymbolSource, ty: Ty) -> Ty {
    let declarations = ReifiedDeclarations {
        direct_supertypes: &|name| Some(source.classifier(name)?.supertypes.iter_ids().collect()),
        variance_at: &|name, index| {
            source
                .classifier(name)?
                .type_param_variances()
                .get(index)
                .copied()
        },
    };
    // The components' semantic join keeps applied type arguments (`Mid<String> & Zed<String>`
    // publishes `Root<String>`). Components whose most specific shared supertypes are still
    // several meet only at `Any`, as kotlinc publishes them.
    let join = |parts: &[Ty]| {
        let joined = CommonSupertypeSolver::new(source).common(parts);
        if joined == Ty::Error {
            None
        } else if matches!(joined.non_null().kind(), TyKind::Intersection(_)) {
            Some(Ty::obj_name(crate::types::wk::any()))
        } else {
            Some(joined)
        }
    };
    approximate_to_super(
        ty,
        &Approximation {
            declarations: &declarations,
            join: Some(&join),
        },
    )
}

fn reified_approximation(ty: Ty, to_super: bool, approximation: &Approximation<'_, '_>) -> Ty {
    match ty.kind() {
        TyKind::Nullable(inner) => {
            let approximated = reified_approximation(inner, to_super, approximation);
            if approximated == inner {
                ty
            } else {
                Ty::nullable(approximated)
            }
        }
        TyKind::PlatformNullable(inner) => {
            let approximated = reified_approximation(inner, to_super, approximation);
            if approximated == inner {
                ty
            } else {
                Ty::platform_nullable(approximated)
            }
        }
        // An intersection fixed below an upper type its own approximation does not reach
        // approximates to that upper type, as kotlinc's approximator does.
        TyKind::Intersection(parts) if to_super => match parts.approximation() {
            Some(upper) => reified_approximation(upper, true, approximation),
            None => approximate_reified_intersection(parts.as_slice(), approximation).unwrap_or(ty),
        },
        TyKind::Intersection(_) => Ty::Nothing,
        TyKind::Obj(classifier, arguments) if !arguments.is_empty() => {
            let approximated = arguments
                .as_slice()
                .iter()
                .enumerate()
                .map(|(index, argument)| {
                    reified_argument(classifier, index, *argument, to_super, approximation)
                })
                .collect::<Vec<_>>();
            if approximated.as_slice() == arguments.as_slice() {
                ty
            } else {
                Ty::obj_args_name(classifier, &approximated)
            }
        }
        _ => ty,
    }
}

fn reified_argument(
    classifier: TypeName,
    index: usize,
    argument: Ty,
    to_super: bool,
    approximation: &Approximation<'_, '_>,
) -> Ty {
    match argument.kind() {
        TyKind::OutProjection(inner) => {
            Ty::out_projection(reified_approximation(inner, to_super, approximation))
        }
        TyKind::InProjection(inner) => {
            Ty::in_projection(reified_approximation(inner, !to_super, approximation))
        }
        TyKind::StarProjection(_) | TyKind::RawProjection(_) => argument,
        _ => match (approximation.declarations.variance_at)(classifier, index) {
            Some(TypeVariance::Out) => reified_approximation(argument, to_super, approximation),
            Some(TypeVariance::In) => reified_approximation(argument, !to_super, approximation),
            Some(TypeVariance::Invariant) if to_super => {
                let approximated = reified_approximation(argument, true, approximation);
                if approximated == argument {
                    argument
                } else {
                    Ty::out_projection(approximated)
                }
            }
            Some(TypeVariance::Invariant) | None => argument,
        },
    }
}

fn approximate_reified_intersection(
    parts: &[Ty],
    approximation: &Approximation<'_, '_>,
) -> Option<Ty> {
    if parts.is_empty() {
        return None;
    }
    if let Some(join) = approximation.join {
        return Some(reified_approximation(join(parts)?, true, approximation));
    }
    let mut names = Vec::with_capacity(parts.len());
    for part in parts {
        names.push(part.non_null().obj_internal()?);
    }
    Some(Ty::obj_name(single_reified_supertype(
        &names,
        approximation.declarations.direct_supertypes,
    )?))
}

fn single_reified_supertype(
    components: &[TypeName],
    direct_supertypes: &dyn Fn(TypeName) -> Option<Vec<TypeName>>,
) -> Option<TypeName> {
    let mut closures = Vec::with_capacity(components.len());
    for name in components {
        closures.push(supertype_closure(*name, direct_supertypes)?);
    }
    let mut common = closures.first().cloned().unwrap_or_default();
    for closure in closures.iter().skip(1) {
        common.retain(|name| closure.contains(name));
    }
    let any = crate::types::wk::any();
    loop {
        if common.is_empty() {
            return Some(any);
        }
        let most = common
            .iter()
            .copied()
            .filter(|name| {
                !common.iter().any(|other| {
                    other != name
                        && supertype_closure(*other, direct_supertypes)
                            .is_some_and(|closure| closure.contains(name))
                })
            })
            .collect::<Vec<_>>();
        if most.len() == 1 {
            return Some(most[0]);
        }
        if most.is_empty() || most.len() == common.len() {
            return Some(any);
        }
        for name in most {
            common.remove(&name);
        }
    }
}

/// A bare type-parameter occurrence whose upper bound admits `null`.
fn admits_null_through_bound(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::TyParam(..)) && ty.upper_bound_admits_null()
}

fn supertype_closure(
    name: TypeName,
    direct_supertypes: &dyn Fn(TypeName) -> Option<Vec<TypeName>>,
) -> Option<HashSet<TypeName>> {
    let mut seen = HashSet::default();
    let mut pending = vec![name];
    let any = crate::types::wk::any();
    while let Some(current) = pending.pop() {
        if !seen.insert(current) {
            continue;
        }
        if current == any {
            continue;
        }
        pending.extend(direct_supertypes(current)?);
        pending.push(any);
    }
    Some(seen)
}

fn closure(source: &dyn SymbolSource, root: Ty) -> Vec<Ty> {
    let mut queue = VecDeque::from([root.non_null()]);
    let mut seen = HashSet::default();
    let mut types = Vec::new();
    let any = Ty::obj_name(crate::types::wk::any());
    while let Some(current) = queue.pop_front() {
        if let Some(parts) = intersection_components(current) {
            queue.extend(parts.iter().copied().map(Ty::non_null));
            continue;
        }
        if !seen.insert(current) {
            continue;
        }
        types.push(current);
        // A type parameter's supertypes are its declared upper bounds.
        if let TyKind::TyParam(_, bound) = current.kind() {
            queue.push_back(bound.non_null());
        }
        queue.extend(
            direct_supertypes(source, current)
                .into_iter()
                .map(Ty::non_null),
        );
        if current != any {
            queue.push_back(any);
        }
    }
    types
}

#[cfg(test)]
mod tests {
    use super::{common_super_types, reified_runtime_type, ReifiedDeclarations};
    use crate::libraries::{Callables, ClassifierDeclaration, LibraryType, ResolvedSymbols};
    use crate::symbol_source::{SymbolNamespace, SymbolSource};
    use crate::types::{type_name, Ty, TypeParameters, TypeVariance};
    use std::sync::Arc;

    /// The two-bound join the solver answers for a pair of lower bounds.
    fn common_super_type(source: &dyn SymbolSource, left: Ty, right: Ty) -> Ty {
        common_super_types(source, &[left, right])
    }

    struct EmptySource;

    impl SymbolSource for EmptySource {}

    struct GenericSource {
        variance: TypeVariance,
    }

    impl SymbolSource for GenericSource {
        fn symbols(
            &self,
            namespace: SymbolNamespace,
            name: &str,
        ) -> std::sync::Arc<ResolvedSymbols> {
            let identity = namespace.existing_classifier(name);
            let classifier = identity.and_then(|identity| {
                let mut classifier = LibraryType::declaration_header();
                if identity.matches("demo/Inv") {
                    classifier.type_parameters = TypeParameters::new(
                        vec!["T".to_string()],
                        vec![Vec::new()],
                        vec![self.variance],
                    );
                    classifier.own_type_parameter_count = classifier.type_params().len();
                } else {
                    let argument = if identity.matches("demo/First") {
                        Ty::obj("demo/Left")
                    } else if identity.matches("demo/Second") {
                        Ty::obj("demo/Right")
                    } else {
                        return None;
                    };
                    classifier.supertype_templates = vec![Ty::obj_args("demo/Inv", &[argument])];
                }
                Some(Arc::new(classifier))
            });
            std::sync::Arc::new(ResolvedSymbols {
                companion_extensions: crate::libraries::Callables::None,
                builtin_classifier: false,
                classifier_name: classifier.as_ref().and(identity),
                classifier_declaration: classifier
                    .as_ref()
                    .and(identity)
                    .map(ClassifierDeclaration::Ordinary),
                classifier,
                callables: Callables::None,
                importable_declaration: false,
            })
        }
    }

    #[test]
    fn inherited_join_keeps_the_applied_common_owner_in_both_operand_orders() {
        let source = GenericSource {
            variance: TypeVariance::Out,
        };
        let first = Ty::obj("demo/First");
        let second = Ty::obj("demo/Second");
        let expected = Ty::obj_args("demo/Inv", &[Ty::obj("kotlin/Any")]);
        for (left, right) in [(first, second), (second, first)] {
            assert_eq!(
                super::super::merge_inferred_ty_from_symbols(Some(&source), left, right),
                expected
            );
            assert_eq!(
                super::super::merge_inferred_lower_bounds_from_symbols(&source, &[left, right]),
                expected
            );
        }
    }

    #[test]
    fn a_deep_invariant_join_is_not_operand_order_dependent() {
        let mut left = Ty::obj("demo/Left");
        let mut right = Ty::obj("demo/Right");
        for _ in 0..24 {
            left = Ty::obj_args("demo/Inv", &[left]);
            right = Ty::obj_args("demo/Inv", &[right]);
        }

        let source = GenericSource {
            variance: TypeVariance::Invariant,
        };
        let left_first = common_super_type(&source, left, right);
        let right_first = common_super_type(&source, right, left);
        assert_eq!(left_first, right_first);
        assert_ne!(left_first, left);
        assert_ne!(left_first, right);
    }

    #[test]
    fn generic_join_uses_the_declared_variance() {
        let left = Ty::obj_args("demo/Inv", &[Ty::obj("demo/Left")]);
        let right = Ty::obj_args("demo/Inv", &[Ty::obj("demo/Right")]);
        let any = Ty::obj("kotlin/Any");

        assert_eq!(
            common_super_type(
                &GenericSource {
                    variance: TypeVariance::Invariant,
                },
                left,
                right,
            ),
            Ty::obj_args("demo/Inv", &[Ty::out_projection(any)])
        );
        assert_eq!(
            common_super_type(
                &GenericSource {
                    variance: TypeVariance::Out,
                },
                left,
                right,
            ),
            Ty::obj_args("demo/Inv", &[any])
        );
        assert_eq!(
            common_super_type(
                &GenericSource {
                    variance: TypeVariance::In,
                },
                left,
                right,
            ),
            // Contravariant arguments meet at the intersection of two unrelated classifiers.
            Ty::obj_args(
                "demo/Inv",
                &[Ty::intersection(&[
                    Ty::obj("demo/Left"),
                    Ty::obj("demo/Right")
                ])]
            )
        );
    }

    #[test]
    fn bottom_does_not_widen_a_covariant_argument() {
        let string = Ty::obj("kotlin/String");
        let source = GenericSource {
            variance: TypeVariance::Out,
        };
        assert_eq!(
            common_super_type(
                &source,
                Ty::obj_args("demo/Inv", &[Ty::Nothing]),
                Ty::obj_args("demo/Inv", &[string]),
            ),
            Ty::obj_args("demo/Inv", &[string])
        );
    }

    #[test]
    fn a_nested_covariant_join_preserves_nullability() {
        let source = GenericSource {
            variance: TypeVariance::Out,
        };
        assert_eq!(
            common_super_type(
                &source,
                Ty::obj_args("demo/Inv", &[Ty::Int]),
                Ty::obj_args("demo/Inv", &[Ty::nullable(Ty::Int)]),
            ),
            Ty::obj_args("demo/Inv", &[Ty::nullable(Ty::Int)])
        );
    }

    fn unbounded(name: &str) -> Ty {
        Ty::ty_param(name, Ty::nullable(Ty::obj("kotlin/Any")))
    }

    #[test]
    fn bottom_keeps_a_bare_type_parameter_in_both_operand_orders() {
        let t = unbounded("T");
        assert_eq!(common_super_type(&EmptySource, t, Ty::Nothing), t);
        assert_eq!(common_super_type(&EmptySource, Ty::Nothing, t), t);
    }

    #[test]
    fn a_repeated_type_parameter_joins_to_itself() {
        let t = unbounded("T");
        assert_eq!(common_super_types(&EmptySource, &[t, t]), t);
    }

    #[test]
    fn bottom_keeps_a_bare_type_parameter_inside_a_covariant_argument() {
        let source = GenericSource {
            variance: TypeVariance::Out,
        };
        let covariant_t = Ty::obj_args("demo/Inv", &[unbounded("T")]);
        let covariant_bottom = Ty::obj_args("demo/Inv", &[Ty::Nothing]);
        assert_eq!(
            common_super_type(&source, covariant_t, covariant_bottom),
            covariant_t
        );
        assert_eq!(
            common_super_type(&source, covariant_bottom, covariant_t),
            covariant_t
        );
    }

    #[test]
    fn a_join_past_a_nullable_bound_parameter_is_nullable() {
        let left = Ty::obj("demo/Left");
        let t = Ty::ty_param("T", Ty::nullable(left));
        assert_eq!(common_super_type(&EmptySource, t, left), Ty::nullable(left));
        assert_eq!(common_super_type(&EmptySource, left, t), Ty::nullable(left));
    }

    #[test]
    fn a_flexible_bound_makes_the_join_flexible_unless_another_is_nullable() {
        let left = Ty::platform_nullable(Ty::obj("demo/Left"));
        let any = Ty::obj("kotlin/Any");
        let joins = [
            ([left, Ty::Unit], Ty::platform_nullable(any)),
            ([Ty::Unit, left], Ty::platform_nullable(any)),
            ([left, Ty::nullable(Ty::Unit)], Ty::nullable(any)),
        ];
        for (bounds, joined) in joins {
            assert_eq!(
                super::CommonSupertypeSolver::new(&EmptySource).common(&bounds),
                joined
            );
        }
    }

    #[test]
    fn a_join_past_a_non_null_bound_parameter_reaches_its_bound() {
        let left = Ty::obj("demo/Left");
        let t = Ty::ty_param("T", left);
        assert_eq!(common_super_type(&EmptySource, t, left), left);
    }

    #[test]
    fn a_missing_generic_declaration_is_not_treated_as_invariant() {
        assert_eq!(
            common_super_type(
                &EmptySource,
                Ty::obj_args("demo/Inv", &[Ty::obj("demo/Left")]),
                Ty::obj_args("demo/Inv", &[Ty::obj("demo/Right")]),
            ),
            Ty::Error
        );
    }

    #[test]
    fn a_missing_generic_declaration_stays_an_error_through_the_lower_bound_merge() {
        let left = Ty::obj_args("demo/Inv", &[Ty::obj("demo/Left")]);
        let right = Ty::obj_args("demo/Inv", &[Ty::obj("demo/Right")]);
        assert_eq!(
            super::super::merge_inferred_ty_from_symbols(Some(&EmptySource), left, right),
            Ty::Error
        );
        assert_eq!(
            super::super::merge_inferred_ty_from_symbols(
                Some(&EmptySource),
                Ty::nullable(left),
                right
            ),
            Ty::Error
        );
    }

    #[test]
    fn an_n_ary_join_does_not_discard_the_original_lower_bounds() {
        let left = Ty::obj("demo/Left");
        let middle = Ty::obj("demo/Middle");
        let right = Ty::obj("demo/Right");
        let forward = common_super_types(&EmptySource, &[left, middle, right]);
        let reverse = common_super_types(&EmptySource, &[right, middle, left]);
        assert_eq!(forward, reverse);
    }

    fn reify(
        ty: Ty,
        direct_supertypes: &dyn Fn(crate::types::TypeName) -> Option<Vec<crate::types::TypeName>>,
    ) -> Ty {
        reified_runtime_type(
            ty,
            &ReifiedDeclarations {
                direct_supertypes,
                variance_at: &|name, _| {
                    [
                        ("demo/In", TypeVariance::In),
                        ("demo/Out", TypeVariance::Out),
                        ("demo/Inv", TypeVariance::Invariant),
                    ]
                    .into_iter()
                    .find_map(|(declared, variance)| {
                        (name == type_name(declared)).then_some(variance)
                    })
                },
            },
        )
    }

    #[test]
    fn an_intersection_reifies_as_its_single_common_supertype() {
        let x = type_name("demo/X");
        let y = type_name("demo/Y");
        let z = type_name("demo/Z");
        let intersection = Ty::intersection(&[Ty::obj_name(x), Ty::obj_name(y)]);
        assert_eq!(
            reify(intersection, &|_| None),
            intersection,
            "a missing classifier hierarchy must not become Any"
        );
        assert_eq!(
            reify(intersection, &|_| Some(Vec::new())),
            Ty::obj_name(crate::types::wk::any())
        );
        assert_eq!(
            reify(intersection, &|name| {
                if name == x || name == y {
                    Some(vec![z])
                } else if name == z {
                    Some(Vec::new())
                } else {
                    None
                }
            }),
            Ty::obj_name(z)
        );
    }

    #[test]
    fn an_intersection_argument_reifies_by_the_position_it_occupies() {
        let intersection = Ty::intersection(&[Ty::obj("demo/X"), Ty::obj("demo/Y")]);
        let unrelated = |_| Some(Vec::new());
        let any = Ty::obj_name(crate::types::wk::any());
        assert_eq!(
            reify(Ty::obj_args("demo/In", &[intersection]), &unrelated),
            Ty::obj_args("demo/In", &[Ty::Nothing])
        );
        assert_eq!(
            reify(Ty::obj_args("demo/Out", &[intersection]), &unrelated),
            Ty::obj_args("demo/Out", &[any])
        );
        assert_eq!(
            reify(Ty::obj_args("demo/Inv", &[intersection]), &unrelated),
            Ty::obj_args("demo/Inv", &[Ty::out_projection(any)])
        );
        assert_eq!(
            reify(
                Ty::obj_args("demo/Out", &[Ty::obj_args("demo/In", &[intersection])]),
                &unrelated
            ),
            Ty::obj_args("demo/Out", &[Ty::obj_args("demo/In", &[Ty::Nothing])])
        );
        assert_eq!(
            reify(Ty::obj_args("demo/Unknown", &[intersection]), &unrelated),
            Ty::obj_args("demo/Unknown", &[intersection]),
            "an undeclared variance is not evidence of a position"
        );
    }
}
