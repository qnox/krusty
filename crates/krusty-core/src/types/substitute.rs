//! Type-parameter substitution. Callers supply a lookup; the walk never builds a map of its own.

use crate::fx_hash::HashMap;
use crate::types::TyKind;

use super::{intern, Ty, TyParamName};

/// A substitution of type parameters, keyed by their semantic identity.
///
/// The map reads and writes like the plain `HashMap` it wraps. It also records which formals are
/// *open*: a formal whose binding rests only on upper constraints is the tightest upper bound seen
/// so far, not a fixed type, so its declared bounds intersect with it instead of being violated by
/// it. The solver that produces the binding is the one place that knows this, so the fact travels
/// with the bindings to every bound check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TyParamBindings {
    map: HashMap<TyParamName, Ty>,
    open: crate::fx_hash::HashSet<TyParamName>,
}

impl TyParamBindings {
    /// Whether `formal`'s binding rests only on upper constraints.
    pub fn is_open(&self, formal: &str) -> bool {
        self.open.contains(formal) && self.map.contains_key(formal)
    }

    /// Record that `formal`'s binding rests only on upper constraints.
    pub fn mark_open(&mut self, formal: TyParamName) {
        self.open.insert(formal);
    }

    /// The formals whose binding rests only on upper constraints.
    pub fn open_formals(&self) -> impl Iterator<Item = &TyParamName> {
        self.open.iter()
    }

    /// Bind every formal of `inferred` that is still unbound here, keeping the formals it records
    /// as open.
    pub fn bind_missing(&mut self, inferred: Self) {
        let Self { map, open } = inferred;
        for (formal, actual) in map {
            let is_open = open.contains(&formal);
            if let std::collections::hash_map::Entry::Vacant(slot) = self.map.entry(formal) {
                slot.insert(actual);
                if is_open {
                    self.open.insert(formal);
                }
            }
        }
    }

    /// Take the open formals of `other` that are still bound here.
    pub fn absorb_open(&mut self, other: &Self) {
        for formal in &other.open {
            if self.map.contains_key(formal.as_str()) {
                self.open.insert(*formal);
            }
        }
    }
}

impl std::ops::Deref for TyParamBindings {
    type Target = HashMap<TyParamName, Ty>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl std::ops::DerefMut for TyParamBindings {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.map
    }
}

impl FromIterator<(TyParamName, Ty)> for TyParamBindings {
    fn from_iter<I: IntoIterator<Item = (TyParamName, Ty)>>(iter: I) -> Self {
        Self {
            map: iter.into_iter().collect(),
            open: Default::default(),
        }
    }
}

impl Extend<(TyParamName, Ty)> for TyParamBindings {
    fn extend<I: IntoIterator<Item = (TyParamName, Ty)>>(&mut self, iter: I) {
        self.map.extend(iter);
    }
}

impl IntoIterator for TyParamBindings {
    type Item = (TyParamName, Ty);
    type IntoIter = <HashMap<TyParamName, Ty> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.map.into_iter()
    }
}

impl<'a> IntoIterator for &'a TyParamBindings {
    type Item = (&'a TyParamName, &'a Ty);
    type IntoIter = <&'a HashMap<TyParamName, Ty> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter()
    }
}

impl<'a> IntoIterator for &'a mut TyParamBindings {
    type Item = (&'a TyParamName, &'a mut Ty);
    type IntoIter = <&'a mut HashMap<TyParamName, Ty> as IntoIterator>::IntoIter;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter_mut()
    }
}

fn compose_in_projection(inner: Ty) -> Ty {
    match inner.kind() {
        TyKind::StarProjection(_) | TyKind::InProjection(_) => inner,
        _ => Ty::in_projection(inner),
    }
}

fn compose_out_projection(inner: Ty) -> Ty {
    match inner.kind() {
        TyKind::StarProjection(_) | TyKind::OutProjection(_) => inner,
        _ => Ty::out_projection(inner),
    }
}

/// How a binding is read at an occurrence whose bound excludes null.
#[derive(Clone, Copy)]
enum BoundNarrowing {
    /// The binding was validated when its classifier was formed; read it unchanged.
    Keep,
    /// Strip the binding's `?`, unless [`binding_satisfies_bound`].
    NonNull,
    /// The occurrence is a written `T & Any`: the binding becomes `binding & Any`, which keeps a
    /// type parameter's identity (`V` becomes `V & Any`).
    DefinitelyNonNull,
    /// The occurrence is Java's flexible `T!`: a not-null binding becomes its flexible `binding!`,
    /// a primitive one included, since a Java type variable holds its boxed form. A nullable or
    /// flexible binding already says all it can, and a type variable binding keeps its own
    /// identity.
    Flexible,
}

/// Whether a type parameter bounded by `bound` reads `binding` as it is: the bound admits `null`,
/// or the binding is a flexible `T!`, which satisfies a not-null bound and keeps both of its faces.
pub fn binding_satisfies_bound(binding: Ty, bound: Ty) -> bool {
    bound.upper_bound_admits_null() || binding.is_platform_nullable()
}

/// A binding read at a flexible occurrence `T!`.
fn flexible_binding(binding: Ty) -> Ty {
    if !binding.is_nullable()
        && !binding.is_platform_nullable()
        && (binding.is_reference() || binding.scalar_value_repr().is_some())
        && !binding.is_ty_param()
    {
        Ty::platform_nullable(binding)
    } else {
        binding
    }
}

/// Substitute semantic type parameters throughout one type shape. This belongs to the type model:
/// providers, overload selection, checking, and lowering all consume the same transformation.
fn substitute_type_parameters<F, P, N>(ty: Ty, lookup: F, preserve_unbound: P, narrowing: N) -> Ty
where
    F: Fn(&str) -> Option<Ty> + Copy,
    P: Fn(&str) -> bool + Copy,
    N: Fn(&str, Ty) -> BoundNarrowing + Copy,
{
    match ty.kind() {
        // A Java raw receiver binds each formal to its erasure: its member reads it as erased.
        TyKind::TyParam(name, bound) | TyKind::Var(name, bound) => lookup(name.as_str())
            .map(Ty::raw_binding_read)
            .map(|binding| match narrowing(name.as_str(), bound) {
                BoundNarrowing::Flexible => flexible_binding(binding),
                BoundNarrowing::Keep => binding,
                BoundNarrowing::NonNull if binding_satisfies_bound(binding, bound) => binding,
                BoundNarrowing::NonNull => binding.non_null(),
                BoundNarrowing::DefinitelyNonNull if bound.upper_bound_admits_null() => binding,
                BoundNarrowing::DefinitelyNonNull => binding.non_null().definitely_non_null(),
            })
            .unwrap_or_else(|| {
                if preserve_unbound(name.as_str()) {
                    ty
                } else {
                    bound.non_null()
                }
            }),
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| {
                    substitute_type_parameters(*parameter, lookup, preserve_unbound, narrowing)
                })
                .collect(),
            substitute_type_parameters(signature.ret, lookup, preserve_unbound, narrowing),
        ),
        // An unbound-preserving walk is identity-only and keeps the provenance wrapper. A real
        // binding consumes the occurrence: concrete nullable types become non-null, while a
        // nullable-bounded symbolic binding becomes that caller parameter's own `T & Any`.
        TyKind::DefinitelyNotNull(inner) => {
            let other = inner;
            match other.kind() {
                TyKind::TyParam(name, bound) | TyKind::Var(name, bound) => {
                    match lookup(name.as_str()).map(Ty::raw_binding_read) {
                        Some(binding) => binding.contributed_through_nullable_formal(),
                        None if preserve_unbound(name.as_str()) => ty,
                        None => bound.contributed_through_nullable_formal(),
                    }
                }
                _ => substitute_type_parameters(other, lookup, preserve_unbound, narrowing)
                    .contributed_through_nullable_formal(),
            }
        }
        TyKind::Nullable(inner) => Ty::nullable(substitute_type_parameters(
            inner,
            lookup,
            preserve_unbound,
            narrowing,
        )),
        TyKind::PlatformNullable(inner) => {
            let substituted =
                substitute_type_parameters(inner, lookup, preserve_unbound, narrowing);
            // `(T..T?)[T := String?]` is `String?`. Both faces of the interval are that
            // nullable type, so the flexible wrapper does not survive.
            if substituted.is_nullable() {
                substituted
            } else if ty.spells_enhanced_flexible() {
                Ty::enhanced_flexible(substituted)
            } else {
                Ty::platform_nullable(substituted)
            }
        }
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(substitute_type_parameters(
            inner,
            lookup,
            preserve_unbound,
            narrowing,
        )),
        TyKind::InProjection(inner) => compose_in_projection(substitute_type_parameters(
            inner,
            lookup,
            preserve_unbound,
            narrowing,
        )),
        TyKind::OutProjection(inner) => compose_out_projection(substitute_type_parameters(
            inner,
            lookup,
            preserve_unbound,
            narrowing,
        )),
        TyKind::StarProjection(inner) => Ty::star_projection(substitute_type_parameters(
            inner,
            lookup,
            preserve_unbound,
            narrowing,
        )),
        TyKind::RawProjection(inner) => Ty::raw_projection(substitute_type_parameters(
            inner,
            lookup,
            preserve_unbound,
            narrowing,
        )),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|argument| {
                    substitute_type_parameters(*argument, lookup, preserve_unbound, narrowing)
                })
                .collect::<Vec<_>>(),
        ),
        TyKind::Intersection(parts) => Ty::intersection_approximated_to(
            &parts
                .iter()
                .map(|part| substitute_type_parameters(*part, lookup, preserve_unbound, narrowing))
                .collect::<Vec<_>>(),
            parts.approximation().map(|approximation| {
                substitute_type_parameters(approximation, lookup, preserve_unbound, narrowing)
            }),
        ),
        _ => ty,
    }
}

/// A type-parameter binding map. The frontend keys bindings by [`TyParamName`]; lowering and
/// backends still key theirs by the identity's text until they move to the typed key.
pub trait TyParamKey: std::borrow::Borrow<str> + Eq + std::hash::Hash {}

impl TyParamKey for TyParamName {}
impl TyParamKey for String {}

/// Whether `formals` declares the type parameter `name`.
pub fn declares_formal<K: TyParamKey>(formals: &[K], name: &str) -> bool {
    formals.iter().any(|formal| formal.borrow() == name)
}

fn recorded_binding<K: TyParamKey>(bindings: &HashMap<K, Ty>, name: &str) -> Option<Ty> {
    bindings.get(name).copied()
}

pub fn ty_subst<K: TyParamKey>(ty: Ty, bindings: &HashMap<K, Ty>) -> Ty {
    substitute_type_parameters(
        ty,
        |name| recorded_binding(bindings, name),
        |_| false,
        |_, _| BoundNarrowing::NonNull,
    )
}

/// Apply a typealias template to its use-site arguments.
///
/// A projection belongs to the alias argument. When that formal occurs directly as a structural
/// function parameter/result, the function component consumes a variance projection and keeps its
/// underlying semantic type. A star stays, exactly as a written `Function0<*>` keeps it
/// (`typealias F<T> = () -> T; F<*>` is `Function0<*>`, whose result reads as the star's `Any?`
/// bound and whose generic signature writes `*`). Projections below a classifier remain written
/// generic arguments and must survive.
pub fn ty_subst_alias_expansion<K: TyParamKey>(ty: Ty, bindings: &HashMap<K, Ty>) -> Ty {
    fn normalize(ty: Ty) -> Ty {
        match ty.kind() {
            TyKind::Fun(signature) => signature.with_components(
                signature
                    .params
                    .iter()
                    .map(|parameter| function_component(normalize(*parameter)))
                    .collect(),
                function_component(normalize(signature.ret)),
            ),
            TyKind::Nullable(inner) => Ty::nullable(normalize(inner)),
            TyKind::PlatformNullable(inner) => Ty::platform_nullable(normalize(inner)),
            TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(normalize(inner)),
            TyKind::DefinitelyNotNull(inner) => {
                Ty::from(TyKind::DefinitelyNotNull(normalize(inner)))
            }
            TyKind::InProjection(inner) => Ty::in_projection(normalize(inner)),
            TyKind::OutProjection(inner) => Ty::out_projection(normalize(inner)),
            TyKind::StarProjection(inner) => Ty::star_projection(normalize(inner)),
            TyKind::RawProjection(inner) => Ty::raw_projection(normalize(inner)),
            TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
                name,
                &arguments
                    .iter()
                    .map(|argument| normalize(*argument))
                    .collect::<Vec<_>>(),
            ),
            TyKind::Intersection(parts) => Ty::intersection_approximated_to(
                &parts
                    .iter()
                    .map(|part| normalize(*part))
                    .collect::<Vec<_>>(),
                parts.approximation().map(normalize),
            ),
            _ => ty,
        }
    }

    fn function_component(ty: Ty) -> Ty {
        match ty.kind() {
            // A star stays as written, as it does in a declared `Function1<*, *>`: the function
            // shape reads it as `Nothing` for an input and its bound for a result.
            TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::RawProjection(inner) => function_component(inner),
            TyKind::Nullable(inner) => Ty::nullable(function_component(inner)),
            TyKind::PlatformNullable(inner) => Ty::platform_nullable(function_component(inner)),
            TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(function_component(inner)),
            TyKind::DefinitelyNotNull(inner) => {
                Ty::from(TyKind::DefinitelyNotNull(function_component(inner)))
            }
            _ => ty,
        }
    }

    normalize(ty_subst(ty, bindings))
}

/// Substitute a callable's own `formals`, reading an unbound one as its bound as [`ty_subst`]
/// does. Every other type parameter belongs to a declaration enclosing the call (`T` of the class
/// whose member is called through `this`); it is in scope at the call site, not a variable of the
/// call, so it stays as written.
pub fn ty_subst_formals<F: TyParamKey, K: TyParamKey>(
    ty: Ty,
    formals: &[F],
    bindings: &HashMap<K, Ty>,
) -> Ty {
    substitute_type_parameters(
        ty,
        |name| recorded_binding(bindings, name),
        |name| !declares_formal(formals, name),
        |_, _| BoundNarrowing::NonNull,
    )
}

pub fn ty_subst_all<K: TyParamKey>(types: &[Ty], bindings: &HashMap<K, Ty>) -> Vec<Ty> {
    types.iter().map(|ty| ty_subst(*ty, bindings)).collect()
}

/// Replace the inline bounds carried by type-parameter references throughout a type shape. Signature
/// decoders first discover formal declarations and type uses independently; this single type-model
/// operation joins them without each decoder growing its own recursive walk.
pub fn ty_with_param_bounds<K: TyParamKey>(ty: Ty, bounds: &HashMap<K, Ty>) -> Ty {
    match ty.kind() {
        TyKind::TyParam(name, current) | TyKind::Var(name, current) => {
            ty.with_symbol_bound(bounds.get(name.as_str()).copied().unwrap_or(current))
        }
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| ty_with_param_bounds(*parameter, bounds))
                .collect(),
            ty_with_param_bounds(signature.ret, bounds),
        ),
        TyKind::DefinitelyNotNull(inner) => Ty::from(TyKind::DefinitelyNotNull(
            ty_with_param_bounds(inner, bounds),
        )),
        TyKind::Nullable(inner) => Ty::nullable(ty_with_param_bounds(inner, bounds)),
        TyKind::PlatformNullable(inner) => {
            Ty::platform_nullable(ty_with_param_bounds(inner, bounds))
        }
        TyKind::MutabilityFlexible(inner) => {
            Ty::mutability_flexible(ty_with_param_bounds(inner, bounds))
        }
        TyKind::InProjection(inner) => Ty::in_projection(ty_with_param_bounds(inner, bounds)),
        TyKind::OutProjection(inner) => Ty::out_projection(ty_with_param_bounds(inner, bounds)),
        TyKind::StarProjection(inner) => Ty::star_projection(ty_with_param_bounds(inner, bounds)),
        TyKind::RawProjection(inner) => Ty::raw_projection(ty_with_param_bounds(inner, bounds)),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|argument| ty_with_param_bounds(*argument, bounds))
                .collect::<Vec<_>>(),
        ),
        TyKind::Intersection(parts) => Ty::intersection_approximated_to(
            &parts
                .iter()
                .map(|part| ty_with_param_bounds(*part, bounds))
                .collect::<Vec<_>>(),
            parts
                .approximation()
                .map(|approximation| ty_with_param_bounds(approximation, bounds)),
        ),
        _ => ty,
    }
}

/// Rebuild inline type-parameter bounds from a complete declaration-owned bound map, recursively
/// hydrating references between formals. A declaration such as `T : U, U : A, B` therefore gives
/// occurrences of `T` the full transitive proof. Cycles retain their first repeated occurrence and
/// terminate without inventing a bound.
pub fn ty_with_transitive_param_bounds<K: TyParamKey>(ty: Ty, bounds: &HashMap<K, Ty>) -> Ty {
    fn hydrate<K: TyParamKey>(
        ty: Ty,
        bounds: &HashMap<K, Ty>,
        visiting: &mut Vec<&'static str>,
    ) -> Ty {
        match ty.kind() {
            TyKind::TyParam(name, current) | TyKind::Var(name, current) => {
                if visiting.contains(&name.as_str()) {
                    return ty;
                }
                visiting.push(name.as_str());
                let declared = bounds.get(name.as_str()).copied().unwrap_or(current);
                let hydrated = hydrate(declared, bounds, visiting);
                visiting.pop();
                ty.with_symbol_bound(hydrated)
            }
            TyKind::Fun(signature) => signature.with_components(
                signature
                    .params
                    .iter()
                    .map(|parameter| hydrate(*parameter, bounds, visiting))
                    .collect(),
                hydrate(signature.ret, bounds, visiting),
            ),
            TyKind::DefinitelyNotNull(inner) => {
                Ty::from(TyKind::DefinitelyNotNull(hydrate(inner, bounds, visiting)))
            }
            TyKind::Nullable(inner) => Ty::nullable(hydrate(inner, bounds, visiting)),
            TyKind::PlatformNullable(inner) => {
                Ty::platform_nullable(hydrate(inner, bounds, visiting))
            }
            TyKind::MutabilityFlexible(inner) => {
                Ty::mutability_flexible(hydrate(inner, bounds, visiting))
            }
            TyKind::InProjection(inner) => Ty::in_projection(hydrate(inner, bounds, visiting)),
            TyKind::OutProjection(inner) => Ty::out_projection(hydrate(inner, bounds, visiting)),
            TyKind::StarProjection(inner) => Ty::star_projection(hydrate(inner, bounds, visiting)),
            TyKind::RawProjection(inner) => Ty::raw_projection(hydrate(inner, bounds, visiting)),
            TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
                name,
                &arguments
                    .iter()
                    .map(|argument| hydrate(*argument, bounds, visiting))
                    .collect::<Vec<_>>(),
            ),
            TyKind::Intersection(parts) => Ty::intersection_approximated_to(
                &parts
                    .iter()
                    .map(|part| hydrate(*part, bounds, visiting))
                    .collect::<Vec<_>>(),
                parts
                    .approximation()
                    .map(|approximation| hydrate(approximation, bounds, visiting)),
            ),
            _ => ty,
        }
    }

    hydrate(ty, bounds, &mut Vec::new())
}

/// Replace declaration-local type-parameter identities throughout a semantic type, including the
/// inline upper bounds carried by nested `TyParam` nodes. Renaming only the outer occurrence leaves
/// chains such as `D : B, B : A` partly keyed by source spelling and breaks bound member lookup.
/// An inference variable keeps its kind; only its identity is renamed.
pub fn ty_rename_params(ty: Ty, identities: &HashMap<&str, &'static str>) -> Ty {
    ty_map_symbols(ty, &|symbol, bound| {
        let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = symbol.kind() else {
            unreachable!("only type parameters and variables are mapped")
        };
        let renamed = identities
            .get(name.as_str())
            .map_or(name, |&identity| TyParamName::new(identity));
        match symbol.kind() {
            TyKind::Var(..) => Ty::type_variable(renamed, bound),
            _ => Ty::from(TyKind::TyParam(renamed, bound)),
        }
    })
}

/// `ty` without the type-use annotations of any function type inside it. Annotations never change
/// which type a declaration names, so an exact signature comparison across declarations ignores them.
pub fn ty_without_type_use_annotations(ty: Ty) -> Ty {
    let strip = ty_without_type_use_annotations;
    match ty.kind() {
        TyKind::Fun(signature) => Ty::fun_with_shape(
            signature
                .params
                .iter()
                .map(|parameter| strip(*parameter))
                .collect(),
            strip(signature.ret),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        )
        .with_function_kind(signature.kind),
        TyKind::Nullable(inner) => Ty::nullable(strip(inner)),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(strip(inner)),
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(strip(inner)),
        TyKind::InProjection(inner) => Ty::in_projection(strip(inner)),
        TyKind::OutProjection(inner) => Ty::out_projection(strip(inner)),
        TyKind::StarProjection(inner) => Ty::star_projection(strip(inner)),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|argument| strip(*argument))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    }
}

/// Rebuild every function type inside `ty`, innermost first: `rebuild` receives each one with its
/// components already rebuilt. Type-parameter bounds keep their identity and are not entered.
pub fn ty_map_functions(ty: Ty, rebuild: &dyn Fn(Ty) -> Ty) -> Ty {
    let map = |ty: Ty| ty_map_functions(ty, rebuild);
    match ty.kind() {
        TyKind::Fun(signature) => rebuild(
            signature.with_components(
                signature
                    .params
                    .iter()
                    .map(|parameter| map(*parameter))
                    .collect(),
                map(signature.ret),
            ),
        ),
        TyKind::DefinitelyNotNull(inner) => Ty::from(TyKind::DefinitelyNotNull(map(inner))),
        TyKind::Nullable(inner) => Ty::nullable(map(inner)),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(map(inner)),
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(map(inner)),
        TyKind::InProjection(inner) => Ty::in_projection(map(inner)),
        TyKind::OutProjection(inner) => Ty::out_projection(map(inner)),
        TyKind::StarProjection(inner) => Ty::star_projection(map(inner)),
        TyKind::RawProjection(inner) => Ty::raw_projection(map(inner)),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|argument| map(*argument))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    }
}

/// Rebuild every type-parameter and inference-variable occurrence of `ty`, innermost bound first:
/// `rebuild` receives the original occurrence and its already-mapped bound.
pub fn ty_map_symbols(ty: Ty, rebuild: &dyn Fn(Ty, Ty) -> Ty) -> Ty {
    let map = |ty: Ty| ty_map_symbols(ty, rebuild);
    match ty.kind() {
        TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => rebuild(ty, map(bound)),
        TyKind::Fun(signature) => signature.with_components(
            signature
                .params
                .iter()
                .map(|parameter| map(*parameter))
                .collect(),
            map(signature.ret),
        ),
        TyKind::DefinitelyNotNull(inner) => Ty::from(TyKind::DefinitelyNotNull(map(inner))),
        TyKind::Nullable(inner) => Ty::nullable(map(inner)),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(map(inner)),
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(map(inner)),
        TyKind::InProjection(inner) => Ty::in_projection(map(inner)),
        TyKind::OutProjection(inner) => Ty::out_projection(map(inner)),
        TyKind::StarProjection(inner) => Ty::star_projection(map(inner)),
        TyKind::RawProjection(inner) => Ty::raw_projection(map(inner)),
        TyKind::Obj(name, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            name,
            &arguments
                .iter()
                .map(|argument| map(*argument))
                .collect::<Vec<_>>(),
        ),
        TyKind::Intersection(parts) => Ty::intersection_approximated_to(
            &parts.iter().map(|part| map(*part)).collect::<Vec<_>>(),
            parts.approximation().map(map),
        ),
        _ => ty,
    }
}

/// `specialized` with each position where `declared` names a type parameter that `replacement`
/// maps rebuilt as that replacement. `specialized` is `declared` after substitution, so the two
/// share their shape down to those positions; wherever the shapes part, `specialized` is kept.
/// Walking the declaration keeps two parameters that were given the same type apart.
pub fn ty_replace_formals_along(
    declared: Ty,
    specialized: Ty,
    replacement: &dyn Fn(&str) -> Option<Ty>,
) -> Ty {
    let along = |declared: Ty, specialized: Ty| {
        ty_replace_formals_along(declared, specialized, replacement)
    };
    match (declared.kind(), specialized.kind()) {
        (TyKind::TyParam(name, _) | TyKind::Var(name, _), _) => {
            replacement(name.as_str()).unwrap_or(specialized)
        }
        (TyKind::Nullable(declared), TyKind::Nullable(specialized)) => {
            Ty::nullable(along(declared, specialized))
        }
        (TyKind::PlatformNullable(declared), TyKind::PlatformNullable(specialized)) => {
            Ty::platform_nullable(along(declared, specialized))
        }
        (TyKind::MutabilityFlexible(declared), TyKind::MutabilityFlexible(specialized)) => {
            Ty::mutability_flexible(along(declared, specialized))
        }
        (TyKind::DefinitelyNotNull(declared), TyKind::DefinitelyNotNull(specialized)) => {
            Ty::from(TyKind::DefinitelyNotNull(along(declared, specialized)))
        }
        (TyKind::InProjection(declared), TyKind::InProjection(specialized)) => {
            Ty::in_projection(along(declared, specialized))
        }
        (TyKind::OutProjection(declared), TyKind::OutProjection(specialized)) => {
            Ty::out_projection(along(declared, specialized))
        }
        (TyKind::Obj(declared_name, declared_arguments), TyKind::Obj(name, arguments))
            if declared_name == name
                && !arguments.is_empty()
                && declared_arguments.len() == arguments.len() =>
        {
            Ty::obj_args_name(
                name,
                &declared_arguments
                    .iter()
                    .zip(arguments.iter())
                    .map(|(declared, specialized)| along(*declared, *specialized))
                    .collect::<Vec<_>>(),
            )
        }
        (TyKind::Fun(declared), TyKind::Fun(signature))
            if declared.params.len() == signature.params.len() =>
        {
            signature.with_components(
                declared
                    .params
                    .iter()
                    .zip(signature.params.iter())
                    .map(|(declared, specialized)| along(*declared, *specialized))
                    .collect(),
                along(declared.ret, signature.ret),
            )
        }
        _ => specialized,
    }
}

/// The type parameters `ty` names outside the supplied declaration scope, each as the type that
/// names it (its bound included), in first-occurrence order and without repeating the same name.
/// When a shallower reference carries only the default `kotlin/Any?` bound and a later occurrence
/// carries an explicit bound, the existing entry is upgraded in place.
pub fn undeclared_type_parameters<F: TyParamKey>(ty: Ty, names: &[F], out: &mut Vec<Ty>) {
    let default_bound = Ty::nullable(Ty::obj("kotlin/Any"));
    let found = std::cell::RefCell::new(Vec::new());
    ty.mentions_marker(&|occurrence| {
        if let TyKind::TyParam(name, _) = occurrence.kind() {
            if !declares_formal(names, &name) {
                found.borrow_mut().push(occurrence.non_null());
            }
        }
        false
    });
    for parameter in found.into_inner() {
        let name = parameter.ty_param_name();
        if let Some(existing) = out
            .iter_mut()
            .find(|existing| existing.ty_param_name() == name)
        {
            if existing.ty_param_bound() == Some(default_bound)
                && parameter.ty_param_bound() != Some(default_bound)
            {
                *existing = parameter;
            }
        } else {
            out.push(parameter);
        }
    }
}

/// Canonicalize declaration-owned type-parameter identities by their ordinal. This is used for
/// declaration-shape equality: two independently declared `<T>` parameters have different semantic
/// identities during inference, but occupy the same slot when comparing callable signatures.
pub fn ty_canonicalize_params<F: TyParamKey>(ty: Ty, formals: &[F]) -> Ty {
    let identities = formals
        .iter()
        .enumerate()
        .map(|(ordinal, formal)| {
            (
                formal.borrow(),
                intern(&format!("\0signature-parameter:{ordinal}")),
            )
        })
        .collect::<HashMap<_, _>>();
    ty_rename_params(ty, &identities)
}

pub fn ty_subst_keep_unbound<K: TyParamKey>(ty: Ty, bindings: &HashMap<K, Ty>) -> Ty {
    substitute_type_parameters(
        ty,
        |name| recorded_binding(bindings, name),
        |_| true,
        |_, _| BoundNarrowing::NonNull,
    )
}

/// Apply inference bindings whose values may name other bound variables, in one substitution of
/// their closure: each binding is expanded through the bindings it names, and a variable is never
/// expanded inside its own expansion. A binding that names its own variable, such as `T := Out<T>`
/// for `interface Out<out T : Out<T>>`, denotes a recursive type; substituting it again and again
/// only builds an ever larger type and never reaches a fixpoint.
pub fn ty_subst_keep_unbound_closed<K: TyParamKey>(ty: Ty, bindings: &HashMap<K, Ty>) -> Ty {
    let expanding = std::cell::RefCell::new(Vec::new());
    closed_substitution(ty, bindings, &expanding)
}

/// Substitute `ty` with each binding expanded in turn, keeping a variable already being expanded.
fn closed_substitution<K: TyParamKey>(
    ty: Ty,
    bindings: &HashMap<K, Ty>,
    expanding: &std::cell::RefCell<Vec<String>>,
) -> Ty {
    substitute_type_parameters(
        ty,
        |name| {
            let binding = recorded_binding(bindings, name)?;
            if expanding.borrow().iter().any(|open| open == name) {
                return None;
            }
            expanding.borrow_mut().push(name.to_string());
            let expanded = closed_substitution(binding, bindings, expanding);
            expanding.borrow_mut().pop();
            Some(expanded)
        },
        |_| true,
        |_, _| BoundNarrowing::NonNull,
    )
}

/// Apply arguments from an already-validated classifier use without narrowing them against the
/// inline bound carried by a symbolic occurrence. Type checking validated `KFunction1<String?, R>`
/// when the classifier was formed; projecting its `invoke` shape must retain `String?` exactly.
pub fn ty_subst_applied_lookup<F>(ty: Ty, lookup: F) -> Ty
where
    F: Fn(&str) -> Option<Ty> + Copy,
{
    substitute_type_parameters(ty, lookup, |_| true, |_, _| BoundNarrowing::Keep)
}

/// Apply a classifier's arguments to one of its supertype templates. Like
/// [`ty_subst_applied_lookup`], an applied argument is not re-narrowed against the formal's
/// declared bound. A template occurrence of a formal that is non-null although the formal's
/// declaration admits null (`open class B<W> : ColumnType<W & Any>()`) is a written `W & Any`, so
/// it reads the argument's definitely-non-null form: `B<String?>` is a `ColumnType<String>`.
/// A Java declaration writes its formals flexibly (`class Sub<T> extends J<T>` is `J<T!>`), and its
/// provider publishes such an occurrence with a platform bound, so `Sub<String>` is a
/// `J<String!>`, exactly as kotlinc's substitution of the flexible `T!` gives.
pub fn ty_subst_supertype_template<F, D>(ty: Ty, lookup: F, written_non_null: D) -> Ty
where
    F: Fn(&str) -> Option<Ty> + Copy,
    D: Fn(&str) -> bool + Copy,
{
    substitute_type_parameters(
        ty,
        lookup,
        |_| true,
        |name, bound| {
            if bound.is_platform_nullable() {
                BoundNarrowing::Flexible
            } else if written_non_null(name) {
                BoundNarrowing::DefinitelyNonNull
            } else {
                BoundNarrowing::Keep
            }
        },
    )
}

pub fn ty_subst_applied_arguments<K: TyParamKey>(ty: Ty, bindings: &HashMap<K, Ty>) -> Ty {
    ty_subst_applied_lookup(ty, |name| recorded_binding(bindings, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nullable_bounded_parameter(name: &'static str) -> Ty {
        Ty::ty_param(name, Ty::nullable(Ty::obj("kotlin/Any")))
    }

    #[test]
    fn closed_bindings_expand_through_each_other_once() {
        let t = nullable_bounded_parameter("call:T");
        let u = nullable_bounded_parameter("call:U");
        let chained = HashMap::from_iter([
            (
                "call:T".to_string(),
                Ty::obj_args("kotlin/collections/List", &[u]),
            ),
            ("call:U".to_string(), Ty::obj("kotlin/String")),
        ]);
        assert_eq!(
            ty_subst_keep_unbound_closed(t, &chained),
            Ty::obj_args("kotlin/collections/List", &[Ty::obj("kotlin/String")])
        );
    }

    #[test]
    fn a_binding_that_names_its_own_variable_is_expanded_once() {
        let t = nullable_bounded_parameter("call:T");
        let recursive = Ty::obj_args("Out", &[t]);
        let bindings = HashMap::from_iter([("call:T".to_string(), recursive)]);
        assert_eq!(ty_subst_keep_unbound_closed(t, &bindings), recursive);
        let mutual = HashMap::from_iter([
            (
                "call:T".to_string(),
                Ty::obj_args("Out", &[nullable_bounded_parameter("call:U")]),
            ),
            ("call:U".to_string(), Ty::obj_args("Out", &[t])),
        ]);
        assert_eq!(
            ty_subst_keep_unbound_closed(t, &mutual),
            Ty::obj_args("Out", &[Ty::obj_args("Out", &[t])])
        );
    }

    #[test]
    fn identity_only_transforms_preserve_definitely_non_null_provenance() {
        let original = nullable_bounded_parameter("owner:T");
        let intersection = Ty::from(TyKind::DefinitelyNotNull(original));
        let identities = HashMap::from_iter([("owner:T", "call:T")]);

        let renamed = ty_rename_params(intersection, &identities);
        let renamed_original = nullable_bounded_parameter("call:T");
        assert_eq!(
            renamed,
            Ty::from(TyKind::DefinitelyNotNull(renamed_original))
        );
        assert_eq!(Ty::nullable(renamed), Ty::nullable(renamed_original));

        let rebound = ty_with_param_bounds(
            intersection,
            &HashMap::from_iter([("owner:T".to_string(), Ty::nullable(Ty::obj("demo/Payload")))]),
        );
        let rebound_original = Ty::ty_param("owner:T", Ty::nullable(Ty::obj("demo/Payload")));
        assert_eq!(
            rebound,
            Ty::from(TyKind::DefinitelyNotNull(rebound_original))
        );
        assert_eq!(Ty::nullable(rebound), Ty::nullable(rebound_original));
    }

    #[test]
    fn transitive_bound_hydration_follows_formals_and_terminates_cycles() {
        let implicit = Ty::nullable(Ty::obj("kotlin/Any"));
        let u = Ty::ty_param("U", implicit);
        let complete_u = Ty::intersection(&[Ty::obj("demo/A"), Ty::obj("demo/B")]);
        let bounds = HashMap::from_iter([("T".to_string(), u), ("U".to_string(), complete_u)]);
        assert_eq!(
            ty_with_transitive_param_bounds(Ty::ty_param("T", implicit), &bounds),
            Ty::ty_param("T", Ty::ty_param("U", complete_u))
        );

        let cyclic = HashMap::from_iter([
            ("T".to_string(), Ty::ty_param("U", implicit)),
            ("U".to_string(), Ty::ty_param("T", implicit)),
        ]);
        assert_eq!(
            ty_with_transitive_param_bounds(Ty::ty_param("T", implicit), &cyclic),
            Ty::ty_param("T", Ty::ty_param("U", Ty::ty_param("T", implicit)))
        );
    }

    #[test]
    fn substitution_preserves_symbolic_provenance_and_consumes_concrete_bindings() {
        let declared = nullable_bounded_parameter("callee:T");
        let intersection = Ty::from(TyKind::DefinitelyNotNull(declared));

        assert_eq!(
            ty_subst_keep_unbound(intersection, &TyParamBindings::default()),
            intersection
        );
        assert_eq!(
            ty_subst(intersection, &TyParamBindings::default()),
            Ty::obj("kotlin/Any")
        );

        let caller = nullable_bounded_parameter("caller:U");
        let symbolic = ty_subst_keep_unbound(
            intersection,
            &HashMap::from_iter([("callee:T".to_string(), caller)]),
        );
        assert_eq!(symbolic, Ty::from(TyKind::DefinitelyNotNull(caller)));
        assert_eq!(Ty::nullable(symbolic), Ty::nullable(caller));

        let concrete = ty_subst_keep_unbound(
            intersection,
            &HashMap::from_iter([("callee:T".to_string(), Ty::nullable(Ty::String))]),
        );
        assert_eq!(concrete, Ty::String);
    }

    #[test]
    fn alias_substitution_keeps_a_star_at_function_boundaries() {
        let formal = Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any")));
        let template = Ty::fun(vec![formal, Ty::obj_args("sample/Box", &[formal])], formal);
        let bindings = HashMap::from_iter([(
            "T".to_string(),
            Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any"))),
        )]);

        let star = Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")));
        assert_eq!(
            ty_subst_alias_expansion(template, &bindings),
            Ty::fun(vec![star, Ty::obj_args("sample/Box", &[star])], star)
        );
    }

    #[test]
    fn a_nullable_binding_of_a_flexible_type_parameter_stays_nullable() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let flexible = Ty::platform_nullable(Ty::ty_param("T", any));
        let string_nullable = Ty::nullable(Ty::String);
        let nullable = HashMap::from_iter([("T".to_string(), string_nullable)]);

        // `(T..T?)[T := String?]` is `String?`, including when `T!` is a type argument.
        assert_eq!(ty_subst_keep_unbound(flexible, &nullable), string_nullable);
        assert_eq!(
            ty_subst_keep_unbound(
                Ty::obj_args("kotlin/collections/List", &[flexible]),
                &nullable
            ),
            Ty::obj_args("kotlin/collections/List", &[string_nullable])
        );
        assert_eq!(
            ty_subst_keep_unbound(
                flexible,
                &HashMap::from_iter([("T".to_string(), Ty::String)])
            ),
            Ty::platform_nullable(Ty::String)
        );
    }

    #[test]
    fn applied_argument_substitution_preserves_nullability_against_a_synthetic_bottom_bound() {
        let placeholder = Ty::ty_param("\0signature-type-argument-0", Ty::Nothing);
        let template = Ty::obj_args("sample/Box", &[placeholder]);
        let nullable = Ty::nullable(Ty::obj("kotlin/Any"));
        let bindings = HashMap::from_iter([("\0signature-type-argument-0".to_string(), nullable)]);

        assert_eq!(
            ty_subst_applied_arguments(template, &bindings),
            Ty::obj_args("sample/Box", &[nullable])
        );
    }

    #[test]
    fn undeclared_type_parameters_upgrades_default_bound_in_first_occurrence_order() {
        let implicit = Ty::nullable(Ty::obj("kotlin/Any"));
        let shallow_t = Ty::ty_param("T", implicit);
        let bounded_t = Ty::ty_param("T", Ty::obj("kotlin/CharSequence"));
        let other_u = Ty::ty_param("U", implicit);
        let carrier = Ty::obj_args("sample/Pair", &[shallow_t, other_u]);
        let bounded_carrier = Ty::obj_args("sample/Box", &[bounded_t]);

        let mut found = Vec::new();
        let none: &[String] = &[];
        undeclared_type_parameters(carrier, none, &mut found);
        undeclared_type_parameters(bounded_carrier, none, &mut found);
        assert_eq!(found, vec![bounded_t, other_u]);
    }
}
