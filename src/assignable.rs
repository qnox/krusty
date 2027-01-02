//! The ONE assignability relation over the full [`Ty`] lattice.
//!
//! Kotlin subtyping — "is a value of type `sub` assignable where `sup` is expected" — for every `Ty`
//! variant in one place: primitives, generic `Obj` (with covariant type arguments), function types
//! (`Fun`, contravariant parameters / covariant return), arrays (covariant element), `Nullable`, the
//! bottom `Nothing`, the `null` literal, and type variables (`TyParam`) checked against their declared
//! bound and resolved through a [`TyCtx`]. The class hierarchy walk and value-class underlying are
//! provided by a [`TypeOracle`] the caller supplies (federated over the user module + classpath), so the
//! relation is platform-neutral: no JVM descriptors, no classpath strings scattered per call site.
//!
//! This replaces the former scatter (`reference_subtype`, `is_classpath_subtype`, `obj_is_subtype`,
//! `arg_subtype_assignable`, `ref_subtype_fits`, `arg_assignable`, `descriptor_arg_subtype_of_param`,
//! `array_covariant_assignable`, `elem_covariant_assignable`, the receiver-argument covariance in
//! `ReceiverMro`), each of which re-implemented one slice — usually erased (dropping type
//! arguments and nullability) and without a type-variable context.

use crate::fx_hash::HashMap;
use crate::types::{Ty, TyKind, TypeName};

/// The class-hierarchy oracle the assignability relation walks. Direct supertypes retain their applied
/// type arguments: `Child<String> : Producer<String>` must not collapse to the bare name `Producer`
/// before declaration-site variance is checked.
pub trait TypeOracle {
    /// The direct applied superclass + superinterfaces of `ty`. Empty when the classifier is unknown
    /// or has none (`kotlin/Any`).
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty>;

    /// Whether the language level approximates a capture that a supertype walk introduces
    /// (`-ImprovedCapturedTypeApproximationInInference`) instead of relating the capture itself.
    fn legacy_captured_approximation(&self) -> bool {
        false
    }

    /// Id-backed class identity comparison used by assignability/coercion walks. Platforms that unify
    /// multiple source names onto one runtime class override this without rendering full internal names.
    fn same_class_name(&self, a: TypeName, b: TypeName) -> bool {
        a == b
    }

    /// Declaration-site variance of one type parameter. Querying one slot avoids cloning complete
    /// variance vectors in the assignability hot path.
    fn type_param_variance(
        &self,
        _internal: TypeName,
        _index: usize,
    ) -> crate::types::TypeVariance {
        crate::types::TypeVariance::Invariant
    }

    /// Readable intersection upper bounds of one classifier type parameter. An empty declaration
    /// has Kotlin's implicit `Any?` bound.
    fn type_param_upper_bounds(&self, _internal: TypeName, _index: usize) -> Vec<Ty> {
        vec![Ty::nullable(Ty::obj("kotlin/Any"))]
    }

    /// Upper bound paired with a platform type's retained lower bound. JVM mapped collections
    /// override this with their read-only face (`MutableList<T>` -> `List<T>`); common array
    /// projection flexibility is added by the assignability relation itself.
    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        lower
    }

    /// Every declared upper bound of type variable `name` (`where T : A, T : B` declares both),
    /// in no particular order. `Ty::TyParam` carries one of them, which need not be the first a
    /// declaration lists. Empty when the oracle does not know the variable. A variable is a
    /// subtype of every one of its bounds.
    fn type_variable_bounds(&self, _name: &str) -> Vec<Ty> {
        Vec::new()
    }
}

/// Apply one normalized classifier record's direct supertype declarations to `ty`.
///
/// This is the common class-model operation shared by live resolution and frozen checker facts.
/// `raw_formals` supplies only the declaration-owned erasure data needed when a raw Java receiver
/// projects through a supertype template that is not a direct use of its own formals.
pub(crate) fn classifier_supertypes(
    classifier: &crate::libraries::LibraryType,
    ty: Ty,
    raw_formals: &dyn Fn(TypeName) -> Option<crate::types::DeclaredFormals>,
) -> Vec<Ty> {
    let projected = classifier_supertypes_from_templates(classifier, ty);
    crate::trace_compiler!(
        "supertype",
        "direct supertypes ty={ty:?} formals={:?} args={:?} templates={:?} applied={projected:?}",
        classifier.type_params,
        ty.type_args(),
        classifier.supertype_templates,
    );
    if !ty.non_null().is_raw_application() || classifier.supertype_templates.is_empty() {
        return projected;
    }

    let formals = classifier.type_params();
    let arguments = ty.type_args();
    let raw_argument = |argument: Ty| match argument.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) => formals
            .iter()
            .position(|formal| *formal == *name)
            .and_then(|index| arguments.get(index).copied()),
        _ => None,
    };
    classifier
        .supertype_templates
        .iter()
        .zip(projected)
        .map(|(template, applied)| match template.kind() {
            // `Parent<C>` keeps `C`'s raw argument. Other nested applications are erased using
            // the normalized formals of the classifier they name.
            TyKind::Obj(name, template_arguments) if !template_arguments.is_empty() => {
                match template_arguments
                    .iter()
                    .map(|argument| raw_argument(*argument))
                    .collect::<Option<Vec<_>>>()
                {
                    Some(raw) => Ty::obj_args_name(name, &raw),
                    None => crate::types::raw_member_type(applied, raw_formals),
                }
            }
            _ => applied,
        })
        .collect()
}

fn classifier_supertypes_from_templates(
    classifier: &crate::libraries::LibraryType,
    ty: Ty,
) -> Vec<Ty> {
    if classifier.supertype_templates.is_empty() {
        return classifier.supertypes.iter_ids().map(Ty::obj_name).collect();
    }
    applied_supertype_templates(
        &classifier.type_parameters,
        &classifier.supertype_templates,
        ty,
    )
}

/// A classifier's direct supertype templates, which name its `formals`, applied to the
/// classifier's application `ty`.
pub(crate) fn applied_supertype_templates(
    formals: &crate::types::TypeParameters<Vec<Vec<Ty>>>,
    templates: &[Ty],
    ty: Ty,
) -> Vec<Ty> {
    // A decoder-placeholder star reads as the star of its declared bound, as it does for members.
    let arguments =
        crate::libraries::application_arguments_with_star_bounds(formals, ty.type_args());
    let bounds = formals.type_param_bounds();
    let formals = formals.type_params();
    let any = Ty::obj_name(crate::types::wk::any());
    // Apply only this classifier's arguments. Enclosing type variables remain symbolic, and
    // applied arguments keep their validated nullability instead of being narrowed again here.
    templates
        .iter()
        .map(|supertype| {
            crate::types::ty_subst_supertype_template(
                *supertype,
                |name| {
                    formals
                        .iter()
                        .position(|formal| formal == name)
                        .map(|index| arguments.get(index).copied().unwrap_or(any))
                },
                |name| {
                    formals
                        .iter()
                        .position(|formal| formal == name)
                        .and_then(|index| bounds.get(index))
                        .is_some_and(|declared| {
                            declared.iter().all(|bound| bound.upper_bound_admits_null())
                        })
                },
            )
        })
        .collect()
}

/// Whether the source type variable `name` meets `sup`: through its inferred binding when it has
/// one, otherwise through its upper bound. A variable with several declared bounds is bounded by
/// their intersection, so it meets `sup` exactly when that intersection does.
fn variable_bound_assignable(
    cx: &TypeRelation<'_>,
    oracle: &dyn TypeOracle,
    sub: Ty,
    name: &str,
    bound: Ty,
    sup: Ty,
) -> bool {
    let upper = cx
        .variables
        .lookup(name)
        .unwrap_or_else(|| declared_upper_bound(oracle, name, bound, |bound| bound));
    upper != sub && assignable_inner(cx, oracle, upper, sup)
}

/// The intersection of type variable `name`'s bounds: `bound`, which `Ty::TyParam` carries, and
/// every bound the oracle reports as declared, each passed through `shape`. The carried bound is
/// one of the declared ones, and the canonical intersection keeps one copy of each.
fn declared_upper_bound(
    oracle: &dyn TypeOracle,
    name: &str,
    bound: Ty,
    shape: impl Fn(Ty) -> Ty,
) -> Ty {
    let declared = oracle.type_variable_bounds(name);
    if declared.is_empty() {
        return shape(bound);
    }
    let bounds = std::iter::once(bound)
        .chain(declared)
        .map(shape)
        .collect::<Vec<_>>();
    Ty::intersection(&bounds)
}

/// Target-independent upper shape of a flexible type whose lower bound is retained in [`Ty`].
/// Array projection flexibility is Kotlin type semantics; the JVM provider only decides that an
/// external declaration has a platform type and supplies its lower bound.
pub(crate) fn platform_shape_upper_bound(lower: Ty) -> Ty {
    match lower.kind() {
        TyKind::Obj(owner, arguments)
            if lower.is_reference_array()
                && matches!(arguments.as_slice(), [argument] if argument.projection_inner().is_none()) =>
        {
            Ty::obj_args_name(owner, &[Ty::out_projection(arguments[0])])
        }
        _ => lower,
    }
}

/// Inferred type-variable bindings. Declared bounds remain on `Ty::TyParam`; keeping the two states
/// separate prevents ordinary subtype checking from treating an unbound `T : Any?` as `Any?`.
#[derive(Default, Clone)]
pub struct TyCtx {
    vars: HashMap<String, Ty>,
}

impl TyCtx {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind a type variable to its inferred type.
    pub fn with_var(mut self, name: &str, ty: Ty) -> Self {
        self.vars.insert(name.to_string(), ty);
        self
    }

    /// Insert a variable binding in place.
    pub fn bind(&mut self, name: &str, ty: Ty) {
        self.vars.insert(name.to_string(), ty);
    }

    fn lookup(&self, name: &str) -> Option<Ty> {
        self.vars.get(name).copied()
    }
}

struct TypeRelation<'a> {
    variables: &'a TyCtx,
    allow_suspend_conversion: bool,
}

fn is_any(t: Ty) -> bool {
    matches!(t.kind(), TyKind::Obj(n, _)
        if crate::types::same(n, crate::types::wk::any())
            || crate::types::same(n, crate::types::wk::java_object()))
}

/// A JVM primitive-family scalar (Kotlin has no implicit widening among these — assignability is exact).
fn is_scalar(t: Ty) -> bool {
    matches!(
        t,
        Ty::Int
            | Ty::Byte
            | Ty::Short
            | Ty::Long
            | Ty::Float
            | Ty::Double
            | Ty::Boolean
            | Ty::Char
            | Ty::UByte
            | Ty::UShort
            | Ty::UInt
            | Ty::ULong
    )
}

/// Whether a value of type `sub` is assignable where `sup` is expected, under Kotlin subtyping.
///
/// - `Nothing` is assignable to everything; `null` to any nullable type; `Error` fits either side
///   (a type error is already reported — do not cascade).
/// - `T` (non-null) is assignable to `T?`; `T?` is NOT assignable to non-null `T`.
/// - `Any`/`Object` (non-null) accepts every non-null value, primitives included (boxing).
/// - Primitives are assignable only to the SAME primitive (no `Int` → `Long`).
/// - `Fun` is contravariant in parameters, covariant in return, matched by arity.
/// - `Array` is covariant in its element (krusty's array model).
/// - `Obj` walks the class hierarchy (via `oracle`) and applies the target classifier's declared
///   variance. Invariant arguments compare after resolving type-variable bindings/bounds.
/// - A value/inline-class value is assignable where its underlying representation is expected.
/// - A `TyParam` is checked through `cx` against its bound.
pub fn is_assignable(cx: &TyCtx, oracle: &dyn TypeOracle, sub: Ty, sup: Ty) -> bool {
    let relation = TypeRelation {
        variables: cx,
        allow_suspend_conversion: true,
    };
    assignable_inner(&relation, oracle, sub, sup)
}

/// The candidates whose result is a subtype of every other candidate's, in the order given: the
/// declarations kotlinc's fake-override builder may keep when a class inherits several with
/// different results. Equal results are equally specific and all stay, so the order decides
/// between them; incomparable results leave none. `subtype(a, b)` tells whether the result of `a`
/// is a subtype of the result of `b`, in the caller's own class model.
pub(crate) fn most_specific_results<T: Copy>(
    candidates: &[T],
    subtype: impl Fn(T, T) -> bool,
) -> Vec<T> {
    candidates
        .iter()
        .copied()
        .filter(|&candidate| candidates.iter().all(|&other| subtype(candidate, other)))
        .collect()
}

/// Kotlin subtyping for type-hierarchy questions such as overload specificity and branch
/// reachability. Suspend conversion is an expression adaptation handled by [`is_assignable`].
pub fn is_subtype(cx: &TyCtx, oracle: &dyn TypeOracle, sub: Ty, sup: Ty) -> bool {
    let relation = TypeRelation {
        variables: cx,
        allow_suspend_conversion: false,
    };
    assignable_inner(&relation, oracle, sub, sup)
}

/// Whether a value of type `ty` can be null, so that a member reached through it needs a safe
/// call (kotlinc's `canBeNull`): a nullable type, or a type parameter that is not a subtype of
/// `Any` because none of its bounds excludes null (`T : String?`, `U : T`). A definitely-non-null
/// occurrence (`T & Any`, after `!!` or a null check) and a flexible platform type cannot.
pub(crate) fn can_be_null(oracle: &dyn TypeOracle, ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Null | TyKind::Nullable(_) => true,
        TyKind::TyParam(..) | TyKind::Var(..) | TyKind::Captured(..) => {
            let any = Ty::obj_name(crate::types::wk::any());
            !is_subtype(&TyCtx::new(), oracle, ty, any)
        }
        _ => false,
    }
}

fn assignable_inner(cx: &TypeRelation<'_>, oracle: &dyn TypeOracle, sub: Ty, sup: Ty) -> bool {
    if sub == sup {
        return true;
    }
    // A capture is one type however far its bound was unrolled where it names itself.
    if let (TyKind::Captured(a, _), TyKind::Captured(b, _)) = (sub.kind(), sup.kind()) {
        if a == b {
            return true;
        }
    }
    // A capture is rigid: its platform form (`Cap!`, a Java parameter read through a projection)
    // admits what the capture admits, and null.
    if let TyKind::PlatformNullable(inner) = sup.kind() {
        if inner.is_captured() {
            return sub == Ty::Null
                || assignable_inner(cx, oracle, sub, inner)
                || assignable_inner(cx, oracle, sub, Ty::nullable(inner));
        }
    }
    // A type parameter's semantic identity is its key. The carried bound is constraint metadata and
    // may be normalized differently while a generic call is instantiated (`Any` versus `Any?`).
    // The same holds of `T & Any`: a recursive bound (`T : Comparable<T & Any>?`) carries the
    // parameter's bound unrolled to different depths.
    let faces = match (sub.kind(), sup.kind()) {
        (TyKind::DefinitelyNotNull(a), TyKind::DefinitelyNotNull(b)) => (a, b),
        _ => (sub, sup),
    };
    if matches!(
        (faces.0.kind(), faces.1.kind()),
        (TyKind::TyParam(a, _), TyKind::TyParam(b, _)) | (TyKind::Var(a, _), TyKind::Var(b, _))
            if a == b
    ) {
        return true;
    }
    // `T & Any` is a subtype of the original parameter and of the non-null intersection of that
    // parameter's upper bounds (`T : Any?` satisfies `Any`; `T : Throwable?` satisfies
    // `Throwable`; `where T : A?, T : B?` satisfies both `A` and `B`). It does not satisfy an
    // unrelated non-null bound.
    if let TyKind::DefinitelyNotNull(original) = sub.kind() {
        if assignable_inner(cx, oracle, original, sup) {
            return true;
        }
        if let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = original.kind() {
            let tightened = declared_upper_bound(oracle, name.as_str(), bound, Ty::non_null);
            if tightened != original && assignable_inner(cx, oracle, tightened, sup) {
                return true;
            }
        }
        // `Cap & Any` is the capture read through its bound with null excluded.
        if let TyKind::Captured(_, bounds) = original.kind() {
            return assignable_inner(cx, oracle, bounds.upper.non_null(), sup);
        }
        return false;
    }
    if sub == Ty::Error || sup == Ty::Error {
        return true;
    }
    if sub == Ty::Nothing {
        return true;
    }
    // A capture is a supertype of its lower bound and of nothing else: two captures of one
    // projection made apart are unrelated types.
    if let TyKind::Captured(_, bounds) = sup.kind() {
        // Another capture is below this one when its own bound is (`Cap(out Cap1)` fits `Cap1`).
        if let TyKind::Captured(_, source) = sub.kind() {
            if assignable_inner(cx, oracle, source.upper, sup) {
                return true;
            }
        }
        return bounds.lower != Ty::Nothing && assignable_inner(cx, oracle, sub, bounds.lower);
    }
    // `T & Any` is the intersection of the parameter and `Any`: a source fits it only when it fits
    // the parameter itself and is non-null. A shared classifier bound is not that proof, since
    // `<T : CharSequence, S : T?>` does not make `T` a subtype of `S & Any`.
    if let TyKind::DefinitelyNotNull(original) = sup.kind() {
        // A flexible source may be read at its non-null lower bound.
        if let TyKind::PlatformNullable(inner) = sub.kind() {
            return assignable_inner(cx, oracle, inner.marked_definitely_not_null(), sup);
        }
        return assignable_inner(cx, oracle, sub, original)
            && assignable_inner(cx, oracle, sub, Ty::obj("kotlin/Any"));
    }
    // A target intersection requires the source to meet every component. Checked before the
    // source arm so `Int & String & Number` is still a subtype of `Int & String`. `Nothing` is
    // already a subtype of every intersection via the arm above.
    if let TyKind::Intersection(parts) = sup.kind() {
        return parts
            .iter()
            .copied()
            .all(|part| assignable_inner(cx, oracle, sub, part));
    }
    // A nullable or flexible target over an intersection (`(A & B)?`, `(A & B)!`) admits what its
    // non-null intersection admits: the value must meet every component, not merely one.
    if let TyKind::Nullable(inner) | TyKind::PlatformNullable(inner) = sup.kind() {
        if matches!(inner.kind(), TyKind::Intersection(_))
            && matches!(sub.kind(), TyKind::Intersection(_))
        {
            return assignable_inner(cx, oracle, sub, inner);
        }
    }
    // `A & B` is a subtype of each component, so it meets a target that any component meets.
    if let TyKind::Intersection(parts) = sub.kind() {
        return parts
            .iter()
            .copied()
            .any(|part| assignable_inner(cx, oracle, part, sup));
    }
    // Projection wrappers are meaningful only as generic arguments. When they reach a recursive
    // comparison, consume their readable bound; `obj_assignable` handles their direction.
    if let TyKind::InProjection(inner)
    | TyKind::OutProjection(inner)
    | TyKind::StarProjection(inner) = sup.kind()
    {
        return assignable_inner(cx, oracle, sub, inner);
    }
    if let TyKind::InProjection(inner)
    | TyKind::OutProjection(inner)
    | TyKind::StarProjection(inner) = sub.kind()
    {
        return assignable_inner(cx, oracle, inner, sup);
    }

    // A Java platform type `T!` is the flexible interval `T..T?`: as a source it may be consumed at
    // either bound, and as a target it accepts values admitted by the nullable upper bound.
    if let TyKind::PlatformNullable(inner) = sup.kind() {
        let upper = platform_shape_upper_bound(oracle.platform_flexible_upper_bound(inner));
        return assignable_inner(cx, oracle, sub, Ty::nullable(upper));
    }
    if let TyKind::PlatformNullable(inner) = sub.kind() {
        return assignable_inner(cx, oracle, inner, sup)
            || assignable_inner(cx, oracle, Ty::nullable(inner), sup);
    }
    // A non-null flexible Java type keeps its lower bound and accepts what its upper face
    // accepts. A collection's upper face is the read-only classifier. A reference array's is
    // `Array<out E>`. As a source the lower face fits wherever either face does, because that
    // face is a subtype of the upper one.
    if let TyKind::MutabilityFlexible(inner) = sup.kind() {
        let upper = platform_shape_upper_bound(oracle.platform_flexible_upper_bound(inner));
        return assignable_inner(cx, oracle, sub, upper);
    }
    if let TyKind::MutabilityFlexible(inner) = sub.kind() {
        return assignable_inner(cx, oracle, inner, sup);
    }

    // Nullability. `null` fits any nullable target; `T` fits `T?`; `T?` does not fit non-null `T`.
    if sub == Ty::Null {
        return matches!(sup.kind(), TyKind::Nullable(_)) || sup == Ty::Null;
    }
    if let TyKind::Nullable(inner) = sup.kind() {
        // `X? <: Y?` compares the non-null face of `X` against the nullable target. Stripping the
        // target's mark as well would reject a symbolic `X : Any?` from `Any?`, even though the
        // complete nullable occurrence is valid. This is the relation used when a nullable value
        // fixes a flexible Java variable (`Foo? <: T!`) and that solution is checked against T's
        // nullable upper bound.
        if let TyKind::Nullable(sub_inner) = sub.kind() {
            return assignable_inner(cx, oracle, sub_inner, sup);
        }
        // A symbolic source has the nullability of its upper bound. Follow that bound before
        // stripping the target's `?`: `<T : Any?>` is a subtype of `Any?` (and therefore fits a
        // star projection), but is not a subtype of non-null `Any`. Preserve the direct `T <: T?`
        // relation without expanding T to an unrelated upper bound first.
        if matches!(
            (sub.kind(), inner.kind()),
            (TyKind::TyParam(source, _), TyKind::TyParam(target, _))
                | (TyKind::Var(source, _), TyKind::Var(target, _))
                if source == target
        ) {
            return true;
        }
        if let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = sub.kind() {
            return variable_bound_assignable(cx, oracle, sub, name.as_str(), bound, sup);
        }
        // A capture has the nullability of its upper bound, and is a subtype of its own `?`.
        if let TyKind::Captured(_, bounds) = sub.kind() {
            return sub == inner || assignable_inner(cx, oracle, bounds.upper, sup);
        }
        return assignable_inner(cx, oracle, sub.non_null(), inner);
    }
    if matches!(sub.kind(), TyKind::Nullable(_)) {
        // sup is non-null here (the `Nullable` sup arm returned above).
        return false;
    }

    // A capture is a subtype of whatever its upper bound is, including a type variable that bound
    // names: `Cap(out E)` fits `E`.
    if let TyKind::Captured(_, bounds) = sub.kind() {
        // Before the improved approximation, a capture read through its bound at a different
        // class (`Cap(DataSub<Cap2>)` against `Data<X>`) relates the bound with its own captures
        // approximated, so `DataSub<out Any?>` rather than `DataSub<Cap2>` meets `Data<X>`.
        let reads_at_another_class = match (
            bounds.upper.kotlin_class_internal(),
            sup.kotlin_class_internal(),
        ) {
            (Some(bound), Some(target)) => !oracle.same_class_name(bound, target),
            _ => false,
        };
        let upper = if oracle.legacy_captured_approximation() && reads_at_another_class {
            bounds.upper.approximate_captures()
        } else {
            bounds.upper
        };
        return assignable_inner(cx, oracle, upper, sup);
    }

    // A source type variable is a subtype of its declared upper bound, including another variable
    // (`<R, T : R>` means `T <: R`). Check this before rejecting an unbound target variable; otherwise
    // the target arm hides the only declared proof of that relation.
    if let (
        TyKind::TyParam(source_name, source_bound) | TyKind::Var(source_name, source_bound),
        TyKind::TyParam(target_name, _) | TyKind::Var(target_name, _),
    ) = (sub.kind(), sup.kind())
    {
        if source_name != target_name {
            return variable_bound_assignable(
                cx,
                oracle,
                sub,
                source_name.as_str(),
                source_bound,
                sup,
            );
        }
    }

    // An unbound target type variable is not its upper bound: `String <: Any?` does not prove
    // `String <: T`. Generic inference must bind T before ordinary assignability is asked. This comes
    // AFTER nullability so the same symbolic type still obeys Kotlin's ordinary `T <: T?` relation;
    // expanding the source `T` to its bound first loses that identity.
    if let TyKind::TyParam(name, _) | TyKind::Var(name, _) = sup.kind() {
        return cx
            .variables
            .lookup(name.as_str())
            .is_some_and(|target| target != sup && assignable_inner(cx, oracle, sub, target));
    }
    if let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = sub.kind() {
        return variable_bound_assignable(cx, oracle, sub, name.as_str(), bound, sup);
    }

    // Everything (a boxed primitive included) is assignable to `Any`/`Object`.
    if is_any(sup) {
        return true;
    }

    // A scalar TARGET admits only the identical scalar — no implicit numeric widening in Kotlin, and no
    // reference is assignable to a primitive. A scalar SOURCE against a reference target boxes and is
    // decided by the boxed class's hierarchy below (`Int` <: `Number`/`Comparable`).
    if is_scalar(sup) {
        return sub == sup;
    }

    match (sub.kind(), sup.kind()) {
        // A nominal function value reaches the declared FunctionN/SuspendFunctionN application
        // of the requested signature through the same applied hierarchy and variance relation.
        (TyKind::Obj(_, _), TyKind::Fun(target)) => {
            obj_assignable(
                cx,
                oracle,
                sub,
                crate::libraries::function_classifiers::supertype_classifier(sup),
            ) || (
                // A value of a class that implements a regular function type converts to the
                // suspend function type at an assignment or call site, as the function type does.
                cx.allow_suspend_conversion && target.suspend && {
                    let regular = Ty::fun_with_shape(
                        target.params.clone(),
                        target.ret,
                        target.context_count,
                        target.has_receiver,
                        false,
                    );
                    obj_assignable(
                        cx,
                        oracle,
                        sub,
                        crate::libraries::function_classifiers::supertype_classifier(regular),
                    )
                }
            )
        }
        (TyKind::Fun(a), TyKind::Fun(b)) => {
            a.params.len() == b.params.len()
                // Suspend conversion can admit a value at an assignment or call site.
                // It does not make the regular function type a subtype of the suspend type.
                && (a.suspend == b.suspend || (cx.allow_suspend_conversion && !a.suspend))
                // Parameters are CONTRAVARIANT: the supertype function's parameter must be assignable to
                // the subtype's (a function taking `Any` is-a function taking `String`). A function
                // type is `FunctionN<in P…, out R>`, so a projected slot compares what it admits: a
                // star or `out` parameter admits only `Nothing` (`(Int) -> R` is a `(*) -> R`).
                && a.params
                    .iter()
                    .zip(b.params.iter())
                    .all(|(sp, pp)| {
                        assignable_inner(
                            cx,
                            oracle,
                            pp.projection_write_ty(),
                            sp.projection_write_ty(),
                        )
                    })
                // Return is COVARIANT: a projected result reads as its bound.
                && assignable_inner(
                    cx,
                    oracle,
                    a.ret.projection_read_ty(),
                    b.ret.projection_read_ty(),
                )
        }
        // A function type projects onto `kotlin/Function<R>` with its own result as the
        // type argument, so the argument check applies: `() -> String` is not a `Function<Int>`.
        (TyKind::Obj(_, _) | TyKind::Fun(_), TyKind::Obj(_, _)) => {
            obj_assignable(cx, oracle, sub, sup)
        }
        _ => {
            // Remaining mixed reference shapes (`Ty::String` vs `Ty::Obj("kotlin/CharSequence")`) compare
            // through their Kotlin class identity.
            class_assignable(oracle, sub, sup)
        }
    }
}

/// Two `Obj` reference types: the sub-class reaches the super-class in the hierarchy AND every type
/// argument matches covariantly.
fn obj_assignable(cx: &TypeRelation<'_>, oracle: &dyn TypeOracle, sub: Ty, sup: Ty) -> bool {
    let Some(applied_sub) = applied_supertype(oracle, sub, sup) else {
        return false;
    };
    let target = sup.obj_internal();
    // A bare target is also the existing owner-reachability query. An explicitly applied
    // target, however, requires every argument, not just a matching zipped prefix.
    if !sup.type_args().is_empty() && sup.type_args().len() != applied_sub.type_args().len() {
        return false;
    }
    sup.type_args()
        .iter()
        .zip(applied_sub.type_args().iter())
        .enumerate()
        .all(|(index, (&p, &a))| {
            // A Java raw argument is the interval from its erasure up to a star. Every argument
            // fits under the star; as a source it supplies its erasure, the lower bound.
            let a = match a.kind() {
                TyKind::RawProjection(erased) => erased,
                _ => a,
            };
            match p.kind() {
                // `A<B> <: A<*>` for every argument `B`: a star projection contains every argument
                // of its parameter. Its carried readable bound is derived from the declaration
                // (kotlinc's `isSubtypeForSameConstructor` skips a star super-argument outright),
                // so it never decides containment: a classpath `Frame<*>` whose bound the metadata
                // reader leaves at `Any?` is the same type as a source `Frame<*>` reading `Bound`.
                TyKind::StarProjection(_) | TyKind::RawProjection(_) => return true,
                TyKind::OutProjection(expected) => {
                    if matches!(a.kind(), TyKind::InProjection(_)) {
                        let readable = target
                            .map(|owner| oracle.type_param_upper_bounds(owner, index))
                            .filter(|bounds| !bounds.is_empty())
                            .unwrap_or_else(|| vec![Ty::nullable(Ty::obj("kotlin/Any"))]);
                        return readable
                            .into_iter()
                            .any(|bound| assignable_inner(cx, oracle, bound, expected));
                    }
                    // `A<out X>` captures its argument with `X` and the parameter's declared
                    // upper bounds, so a parameter that excludes null (a Java parameter's `Any!`
                    // included) makes every value read from it non-null.
                    let readable = match a.kind() {
                        TyKind::OutProjection(inner)
                            if target.is_some_and(|owner| {
                                oracle
                                    .type_param_upper_bounds(owner, index)
                                    .into_iter()
                                    .any(|bound| bound_admits_null(bound) != Some(true))
                            }) =>
                        {
                            inner.definitely_non_null()
                        }
                        _ => a.projection_inner().unwrap_or(a),
                    };
                    return assignable_inner(cx, oracle, readable, expected);
                }
                TyKind::InProjection(expected) => {
                    if matches!(
                        a.kind(),
                        TyKind::OutProjection(_) | TyKind::StarProjection(_)
                    ) {
                        return expected == Ty::Nothing;
                    }
                    return assignable_inner(
                        cx,
                        oracle,
                        expected,
                        a.projection_inner().unwrap_or(a),
                    );
                }
                _ => {}
            }
            match target
                .map(|owner| oracle.type_param_variance(owner, index))
                .unwrap_or(crate::types::TypeVariance::Invariant)
            {
                crate::types::TypeVariance::Out => assignable_inner(cx, oracle, a, p),
                crate::types::TypeVariance::In => assignable_inner(cx, oracle, p, a),
                crate::types::TypeVariance::Invariant => match a.kind() {
                    // `A<in X>` captures its argument as `C` with lower bound `X` and the
                    // parameter's declared upper bounds. kotlinc compares that captured type for
                    // equality with the invariant argument, so `Class<in Any!>` is a `Class<Any>`:
                    // a Java parameter's `Any!` bound reaches it.
                    TyKind::InProjection(lower) => {
                        assignable_inner(cx, oracle, p, lower)
                            && target
                                .map(|owner| oracle.type_param_upper_bounds(owner, index))
                                .filter(|bounds| !bounds.is_empty())
                                .unwrap_or_else(|| vec![Ty::nullable(Ty::obj("kotlin/Any"))])
                                .into_iter()
                                .all(|bound| assignable_inner(cx, oracle, bound, p))
                    }
                    _ => same_flexible_type_with(
                        ShapeComparison::arguments(oracle),
                        normalized_type_argument(cx.variables, a),
                        normalized_type_argument(cx.variables, p),
                    ),
                },
            }
        })
}

fn same_type_argument_with(comparison: ShapeComparison<'_>, left: Ty, right: Ty) -> bool {
    match (left.kind(), right.kind()) {
        // A parameter is one argument with another of the same name. A recursive bound such as
        // `T : Comparable<T>` stays that parameter across declarations. As a type argument, a
        // parameter and its `T & Any` face are that same argument: inference joins them, and
        // `Enum<T>` is met by the face. Comparing two declarations' shapes keeps them apart:
        // there `K & Any` is a different parameter type from `K`.
        (TyKind::TyParam(a, a_bound), TyKind::TyParam(b, b_bound))
        | (TyKind::Var(a, a_bound), TyKind::Var(b, b_bound)) => {
            a == b
                && (comparison.parameters == ParameterFaces::Joined
                    || same_parameter_face(a_bound, b_bound))
        }
        // `T & Any` has two spellings: the provenance wrapper a nullable binding leaves and the
        // compact parameter whose occurrence bound excludes null. They are one argument.
        (TyKind::DefinitelyNotNull(a), TyKind::DefinitelyNotNull(b)) => {
            same_flexible_type_with(comparison, a, b)
        }
        (TyKind::DefinitelyNotNull(wrapped), TyKind::TyParam(name, bound))
        | (TyKind::TyParam(name, bound), TyKind::DefinitelyNotNull(wrapped)) => {
            !bound.upper_bound_admits_null()
                && matches!(wrapped.kind(), TyKind::TyParam(inner, _) if inner == name)
        }
        (TyKind::DefinitelyNotNull(wrapped), TyKind::Var(name, bound))
        | (TyKind::Var(name, bound), TyKind::DefinitelyNotNull(wrapped)) => {
            !bound.upper_bound_admits_null()
                && matches!(wrapped.kind(), TyKind::Var(inner, _) if inner == name)
        }
        // A capture is one type however far its bound was unrolled where it names itself.
        (TyKind::Captured(a, _), TyKind::Captured(b, _)) => a == b,
        (TyKind::Obj(a, aa), TyKind::Obj(b, ba)) => {
            a == b
                && aa.len() == ba.len()
                && aa
                    .iter()
                    .zip(ba)
                    .all(|(&left, &right)| same_flexible_type_with(comparison, left, right))
        }
        (TyKind::Nullable(a), TyKind::Nullable(b))
        | (TyKind::PlatformNullable(a), TyKind::PlatformNullable(b))
        | (TyKind::InProjection(a), TyKind::InProjection(b))
        | (TyKind::OutProjection(a), TyKind::OutProjection(b)) => {
            same_flexible_type_with(comparison, a, b)
        }
        // A Java raw argument is the interval from its erasure up to a star, so it is the same
        // argument as a star or as a type equal to its erasure.
        (TyKind::RawProjection(_), TyKind::StarProjection(_))
        | (TyKind::StarProjection(_), TyKind::RawProjection(_)) => true,
        (TyKind::RawProjection(erased), _) => same_flexible_type_with(comparison, erased, right),
        (_, TyKind::RawProjection(erased)) => same_flexible_type_with(comparison, left, erased),
        // Two stars in one argument slot are one projection, whatever readable bound each carries:
        // the bound is derived from the declaration, not part of the projection's identity.
        (TyKind::StarProjection(_), TyKind::StarProjection(_)) => true,
        // A star projection is the `out` projection of its readable bound: `Resp<*>` is
        // `Resp<out Any?>`, and a Java wildcard `Resp<?>` arrives as `Resp<out Any!>`. Inside an
        // invariant argument the two spellings are one type.
        (TyKind::StarProjection(bound), TyKind::OutProjection(other))
        | (TyKind::OutProjection(other), TyKind::StarProjection(bound)) => {
            same_flexible_type_with(comparison, bound, other)
        }
        (TyKind::Fun(a), TyKind::Fun(b)) => {
            a.context_count == b.context_count
                && a.has_receiver == b.has_receiver
                && a.suspend == b.suspend
                && a.params.len() == b.params.len()
                && a.params
                    .iter()
                    .zip(&b.params)
                    .all(|(&left, &right)| same_flexible_type_with(comparison, left, right))
                && same_flexible_type_with(comparison, a.ret, b.ret)
        }
        // An intersection is the set of its components. The order inference found them in is
        // only how it is spelled, so `A & B` and `B & A` are one argument.
        (TyKind::Intersection(a), TyKind::Intersection(b)) => {
            crate::types::same_component_set(&a, &b, |left, right| {
                same_flexible_type_with(comparison, left, right)
            })
        }
        _ => left == right,
    }
}

/// How a comparison treats a type parameter and its `T & Any` face.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ParameterFaces {
    /// One type argument: inference joins a parameter with its definitely-non-null face.
    Joined,
    /// Two declaration shapes: `T & Any` and `T` are different parameter types.
    Distinct,
}

/// Whether two occurrences of one parameter, carrying these occurrence bounds, are the same face
/// of it. `T & Any` tightens a bound that admits null to one that does not. A flexible bound such
/// as a Java parameter's `Any!` admits either face, so it agrees with both: a Kotlin `<T : Any>`
/// declaration shares a slot with a Java `<T>`.
fn same_parameter_face(left: Ty, right: Ty) -> bool {
    match (bound_admits_null(left), bound_admits_null(right)) {
        (Some(left), Some(right)) => left == right,
        _ => true,
    }
}

/// Whether two types that subtyping already relates both ways agree on every type parameter's
/// face. Subtyping relates a parameter to itself whatever its occurrence bound, so it equates `T`
/// with `T & Any`; kotlinc does not. A position that is flexible on either side (a Java type, a
/// mutability-flexible collection) admits either face, and a position where the two shapes part
/// was already decided by subtyping.
pub(crate) fn parameter_faces_agree(
    left: Ty,
    right: Ty,
    formal_is_flexible: &dyn Fn(TypeName, usize) -> bool,
) -> bool {
    let arguments = |owner: TypeName, left: &[Ty], right: &[Ty]| {
        left.len() != right.len()
            || left
                .iter()
                .zip(right)
                .enumerate()
                .all(|(index, (&left, &right))| {
                    argument_faces_agree(
                        left,
                        right,
                        formal_is_flexible(owner, index),
                        formal_is_flexible,
                    )
                })
    };
    let each = |left: &[Ty], right: &[Ty]| {
        left.len() != right.len()
            || left
                .iter()
                .zip(right)
                .all(|(&left, &right)| parameter_faces_agree(left, right, formal_is_flexible))
    };
    match (left.kind(), right.kind()) {
        (TyKind::TyParam(a, a_bound), TyKind::TyParam(b, b_bound))
        | (TyKind::Var(a, a_bound), TyKind::Var(b, b_bound)) => {
            a != b || same_parameter_face(a_bound, b_bound)
        }
        (TyKind::DefinitelyNotNull(wrapped), _) => {
            parameter_faces_agree(wrapped.definitely_non_null(), right, formal_is_flexible)
        }
        (_, TyKind::DefinitelyNotNull(wrapped)) => {
            parameter_faces_agree(left, wrapped.definitely_non_null(), formal_is_flexible)
        }
        (TyKind::Nullable(left), TyKind::Nullable(right))
        | (TyKind::InProjection(left), TyKind::InProjection(right))
        | (TyKind::OutProjection(left), TyKind::OutProjection(right)) => {
            parameter_faces_agree(left, right, formal_is_flexible)
        }
        (TyKind::Obj(a, left), TyKind::Obj(b, right)) => a != b || arguments(a, &left, &right),
        // A flexible classifier is its lower bound's arguments: only the outer nullability is open.
        (TyKind::PlatformNullable(left), TyKind::PlatformNullable(right))
            if is_classifier_shape(left) && is_classifier_shape(right) =>
        {
            parameter_faces_agree(left, right, formal_is_flexible)
        }
        (TyKind::PlatformNullable(left), _) if is_classifier_shape(left) => {
            parameter_faces_agree(left, right, formal_is_flexible)
        }
        (_, TyKind::PlatformNullable(right)) if is_classifier_shape(right) => {
            parameter_faces_agree(left, right, formal_is_flexible)
        }
        (TyKind::Fun(left), TyKind::Fun(right)) => {
            each(&left.params, &right.params)
                && parameter_faces_agree(left.ret, right.ret, formal_is_flexible)
        }
        _ => true,
    }
}

/// Whether `ty` is a classifier or function type, whose arguments carry parameter faces.
fn is_classifier_shape(ty: Ty) -> bool {
    matches!(ty.kind(), TyKind::Obj(..) | TyKind::Fun(_))
}

/// [`parameter_faces_agree`] for one classifier argument. An invariant argument that is a Java
/// type variable bound to a type parameter `E` is `E!`, which equals `E`, `E?` and `E & Any`
/// alike. Under an `in` projection it spans `E` to `E?` only, and so it does under an `out`
/// projection of a classifier whose own parameter is not flexible: kotlinc reports
/// `KotlinBox<out E & Any>` as overriding nothing beside `KotlinBox<? extends T>`, while
/// `KotlinBox<out E?>` overrides it. A Java classifier's parameter is flexible itself, so there
/// `Supplier<out E & Any>` overrides `Supplier<? extends T>`.
fn argument_faces_agree(
    left: Ty,
    right: Ty,
    argument_formal_is_flexible: bool,
    formal_is_flexible: &dyn Fn(TypeName, usize) -> bool,
) -> bool {
    let excluded = |left: Ty, right: Ty| {
        flexible_parameter_against_non_null_face(left, right)
            || flexible_parameter_against_non_null_face(right, left)
    };
    match (left.kind(), right.kind()) {
        (TyKind::InProjection(left), TyKind::InProjection(right)) => {
            !excluded(left, right) && parameter_faces_agree(left, right, formal_is_flexible)
        }
        (TyKind::OutProjection(left), TyKind::OutProjection(right)) => {
            (argument_formal_is_flexible || !excluded(left, right))
                && parameter_faces_agree(left, right, formal_is_flexible)
        }
        _ => parameter_faces_agree(left, right, formal_is_flexible),
    }
}

/// Whether `flexible` is a flexible type variable `E!` and `other` the not-null face of the same
/// parameter. Source `E & Any` is the parameter with its occurrence bound tightened to not-null.
fn flexible_parameter_against_non_null_face(flexible: Ty, other: Ty) -> bool {
    let TyKind::PlatformNullable(parameter) = flexible.kind() else {
        return false;
    };
    let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = parameter.kind() else {
        return false;
    };
    let (is_dnn, other) = match other.kind() {
        TyKind::DefinitelyNotNull(wrapped) => (true, wrapped),
        _ => (false, other),
    };
    matches!(
        other.kind(),
        TyKind::TyParam(other_name, _) | TyKind::Var(other_name, _) if other_name == name
    ) && parameter.upper_bound_admits_null()
        && (is_dnn || !other.upper_bound_admits_null())
}

/// Whether a bound chain admits `null`, or `None` where it ends at a flexible platform type.
fn bound_admits_null(bound: Ty) -> Option<bool> {
    let mut current = bound;
    let mut seen = crate::fx_hash::HashSet::default();
    loop {
        match current.kind() {
            TyKind::Nullable(_) | TyKind::Null => return Some(true),
            TyKind::PlatformNullable(_) => return None,
            TyKind::TyParam(name, next) | TyKind::Var(name, next) if seen.insert(name) => {
                current = next
            }
            TyKind::Captured(_, bounds) => current = bounds.upper,
            _ => return Some(false),
        }
    }
}

/// The context of one type-shape comparison: the hierarchy facts it may consult and how it treats
/// a type parameter's faces.
#[derive(Clone, Copy)]
struct ShapeComparison<'a> {
    oracle: &'a dyn TypeOracle,
    parameters: ParameterFaces,
}

impl<'a> ShapeComparison<'a> {
    fn arguments(oracle: &'a dyn TypeOracle) -> Self {
        ShapeComparison {
            oracle,
            parameters: ParameterFaces::Joined,
        }
    }
}

/// Semantic type-shape equality with Java platform nullability treated as its flexible interval.
/// This is shared by invariant type-argument comparison and declaration override-slot matching;
/// neither operation may turn the provider's `T!` into a fixed nullable or non-null type.
/// Callers outside assignability compare nullability only; the hierarchy oracle supplies a
/// collection's read-only upper face when one is in scope.
pub(crate) fn same_flexible_type(left: Ty, right: Ty) -> bool {
    same_flexible_type_with(ShapeComparison::arguments(&NullOracle), left, right)
}

/// Declaration-shape equality, for two signatures whose formals were canonicalized onto shared
/// slots. It is [`same_flexible_type`] except that a parameter's `T & Any` face is a different
/// type from the parameter: `fun <K> of(vararg k: K & Any)` and `fun <K> of(k: K)` disagree.
pub(crate) fn same_declaration_shape(left: Ty, right: Ty) -> bool {
    same_flexible_type_with(
        ShapeComparison {
            oracle: &NullOracle,
            parameters: ParameterFaces::Distinct,
        },
        left,
        right,
    )
}

pub(crate) struct NullOracle;

impl TypeOracle for NullOracle {
    fn direct_supertypes(&self, _ty: Ty) -> Vec<Ty> {
        Vec::new()
    }
}

fn same_flexible_type_with(comparison: ShapeComparison<'_>, left: Ty, right: Ty) -> bool {
    match (left.kind(), right.kind()) {
        (TyKind::PlatformNullable(left), TyKind::PlatformNullable(right)) => {
            flexible_bound_matches(comparison, left, right)
                || flexible_bound_matches(comparison, right, left)
        }
        (TyKind::PlatformNullable(inner), _) => flexible_bound_matches(comparison, inner, right),
        (_, TyKind::PlatformNullable(inner)) => flexible_bound_matches(comparison, inner, left),
        // A Java type variable written as a classifier argument (`Key<T!>`) is the parameter whose
        // occurrence bound is platform: it spans `T & Any` to `T?`, so it is the same argument as
        // the parameter spelled with either nullability.
        (TyKind::TyParam(name, bound), _)
            if bound.is_platform_nullable() && names_parameter_either_way(name, right) =>
        {
            true
        }
        (_, TyKind::TyParam(name, bound))
            if bound.is_platform_nullable() && names_parameter_either_way(name, left) =>
        {
            true
        }
        (TyKind::MutabilityFlexible(left), TyKind::MutabilityFlexible(right)) => {
            same_type_argument_with(comparison, left, right)
        }
        (TyKind::MutabilityFlexible(inner), _) => {
            mutability_bound_matches(comparison, inner, right)
        }
        (_, TyKind::MutabilityFlexible(inner)) => mutability_bound_matches(comparison, inner, left),
        _ => same_type_argument_with(comparison, left, right),
    }
}

/// Whether `ty` is the type parameter `name` or its nullable face, whatever occurrence bound it
/// carries.
fn names_parameter_either_way(name: crate::types::TyParamName, ty: Ty) -> bool {
    let parameter = match ty.kind() {
        TyKind::Nullable(inner) | TyKind::DefinitelyNotNull(inner) => inner,
        _ => ty,
    };
    matches!(parameter.kind(), TyKind::TyParam(other, _) | TyKind::Var(other, _) if other == name)
}

/// `other` matches `inner` at either bound of its flexible interval: the retained lower bound,
/// its definitely-non-null face (a parameter's `T!` spans `T & Any` to `T?`), that bound made
/// nullable, or the oracle's read-only collection face of the lower bound.
fn flexible_bound_matches(comparison: ShapeComparison<'_>, inner: Ty, other: Ty) -> bool {
    let upper = platform_shape_upper_bound(comparison.oracle.platform_flexible_upper_bound(inner));
    same_type_argument_with(comparison, other, inner)
        || same_type_argument_with(comparison, other, inner.definitely_non_null())
        || same_type_argument_with(comparison, other, inner.marked_definitely_not_null())
        || same_type_argument_with(comparison, other, Ty::nullable(inner))
        // `(T & Any)!` spans `T & Any` to `T?`, so `T` itself lies inside it.
        || matches!(inner.kind(), TyKind::DefinitelyNotNull(original)
            if same_type_argument_with(comparison, other, original))
        || (upper != inner
            && (same_type_argument_with(comparison, other, upper)
                || same_type_argument_with(comparison, other, Ty::nullable(upper))))
}

/// `other` matches a non-null flexible Java type at its lower bound or its upper face: the
/// read-only collection, or `Array<out E>` for a reference array.
fn mutability_bound_matches(comparison: ShapeComparison<'_>, inner: Ty, other: Ty) -> bool {
    let upper = platform_shape_upper_bound(comparison.oracle.platform_flexible_upper_bound(inner));
    same_type_argument_with(comparison, other, inner)
        || (upper != inner && same_type_argument_with(comparison, other, upper))
}

/// Resolve a generic argument only for invariant identity comparison. A free type parameter becomes
/// its declared bound; an inferred parameter becomes its binding. It is deliberately not a wildcard:
/// `Box<T : Any>` is therefore not assignable to `Box<String>` until inference binds `T` to `String`.
fn normalized_type_argument(cx: &TyCtx, ty: Ty) -> Ty {
    fn resolve(cx: &TyCtx, current: Ty, origin: Ty) -> Ty {
        let (TyKind::TyParam(name, _) | TyKind::Var(name, _)) = current.kind() else {
            return current;
        };
        let Some(next) = cx.lookup(name.as_str()) else {
            return current;
        };
        if next == current || next == origin {
            current
        } else {
            resolve(cx, next, origin)
        }
    }

    resolve(cx, ty, ty)
}

/// Map `sub` through its applied generic hierarchy to the classifier denoted by `sup`, keeping the
/// type arguments the hierarchy carries (`Login` against `BaseCmd` → `BaseCmd<Cmd>`). This single
/// walk serves both erased class reachability and generic argument comparison, so no caller can
/// observe the class relationship while silently discarding the supertype template.
pub(crate) fn applied_supertype(oracle: &dyn TypeOracle, sub: Ty, sup: Ty) -> Option<Ty> {
    let target = sup.kotlin_class_internal()?;
    let mut seen = crate::fx_hash::HashSet::default();
    // A FUNCTION TYPE has no class identity of its own — `(P) -> R` names no classifier — but it
    // has supertypes: the oracle answers `kotlin.Function<R>` for it, which is Kotlin's own
    // hierarchy. So the walk starts from `sub` whether or not `sub` can name itself, and only the
    // match test needs a name. Requiring one up front made this return `None` for every function
    // type, so a lambda was not assignable to a `Function<R>` parameter at all.
    if let Some(start) = sub.kotlin_class_internal() {
        seen.insert(start);
    }
    let mut stack = vec![sub];
    while let Some(cur) = stack.pop() {
        // A capture names no class: its supertypes are those of its upper bound.
        if let TyKind::Captured(_, bounds) = cur.kind() {
            stack.push(bounds.upper);
            continue;
        }
        if cur
            .kotlin_class_internal()
            .is_some_and(|owner| oracle.same_class_name(owner, target))
        {
            return Some(cur);
        }
        let direct = oracle.direct_supertypes(cur);
        stack.extend(direct.into_iter().filter(|supertype| {
            supertype
                .kotlin_class_internal()
                .is_some_and(|name| seen.insert(name))
        }));
    }
    None
}

fn class_assignable(oracle: &dyn TypeOracle, sub: Ty, sup: Ty) -> bool {
    applied_supertype(oracle, sub, sup).is_some()
}

/// The breadth-first applied hierarchy above `root`, `root` itself first at depth 0, where
/// `parents` answers an applied classifier's direct supertypes. Each classifier appears once, at
/// its first application; one declaring no supertype has `kotlin.Any`'s.
pub(crate) fn applied_hierarchy_through(
    root: Ty,
    mut parents: impl FnMut(TypeName, Ty) -> Vec<Ty>,
) -> Vec<(TypeName, Ty, usize)> {
    let Some(internal) = root.kotlin_class_internal() else {
        return Vec::new();
    };
    let mut pending = std::collections::VecDeque::from([(internal, root, 0)]);
    let mut seen = crate::fx_hash::HashSet::default();
    let mut hierarchy = Vec::new();
    while let Some((owner, applied, depth)) = pending.pop_front() {
        if !seen.insert(owner) {
            continue;
        }
        hierarchy.push((owner, applied, depth));
        let parents = with_implicit_any(owner, parents(owner, applied));
        pending.extend(
            parents
                .into_iter()
                .filter_map(|parent| Some((parent.kotlin_class_internal()?, parent, depth + 1))),
        );
    }
    hierarchy
}

/// A classifier's direct supertypes including Kotlin's implicit root: one that declares no
/// supertype still inherits `kotlin.Any`'s members, and an override of `toString`, `equals` or
/// `hashCode` overrides that declaration.
pub(crate) fn with_implicit_any(owner: TypeName, mut parents: Vec<Ty>) -> Vec<Ty> {
    let any = crate::types::wk::any();
    if parents.is_empty() && owner != any {
        parents.push(Ty::obj_name(any));
    }
    parents
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Ty;

    /// A tiny hand-wired hierarchy oracle for the relation's unit tests.
    struct Fake;
    impl TypeOracle for Fake {
        fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
            // What `hierarchy_projection` states for the real oracle: `(P) -> R` is a
            // `kotlin.Function<R>`.
            if let TyKind::Fun(signature) = ty.non_null().kind() {
                return vec![Ty::obj_args("kotlin/Function", &[signature.ret])];
            }
            let Some(internal) = ty.kotlin_class_internal() else {
                return Vec::new();
            };
            if internal.matches("app/Exact") {
                return vec![g("app/Source", ty.type_args())];
            }
            if internal.matches("app/Anonymous") {
                return vec![g("app/Box", ty.type_args())];
            }
            if internal.matches("kotlin/collections/List") {
                return vec![g("kotlin/collections/Iterable", ty.type_args())];
            }
            if internal.matches("kotlin/collections/MutableList") {
                return vec![g("kotlin/collections/List", ty.type_args())];
            }
            if internal.matches("app/EntityImpl") {
                let data = ty
                    .type_args()
                    .first()
                    .copied()
                    .unwrap_or_else(|| s("kotlin/Any"));
                return vec![g("app/Entity", &[data, g("app/EntityImpl", &[data])])];
            }
            let s: &[&str] = match internal {
                n if n.matches("kotlin/String") => &["kotlin/CharSequence", "kotlin/Comparable"],
                n if n.matches("kotlin/CharSequence") => &["kotlin/Any"],
                n if n.matches("kotlin/Comparable") => &["kotlin/Any"],
                n if n.matches("kotlin/collections/Iterable") => &["kotlin/Any"],
                n if n.matches("kotlin/Int") || n.matches("kotlin/Double") => &["kotlin/Number"],
                n if n.matches("kotlin/Number") => &["kotlin/Any"],
                n if n.matches("app/Dog") => &["app/Animal"],
                n if n.matches("app/Animal") => &["kotlin/Any"],
                _ => &[],
            };
            s.iter().map(|x| Ty::obj(x)).collect()
        }
        fn same_class_name(&self, a: TypeName, b: TypeName) -> bool {
            a == b
                || ((a.matches("canonical/Readonly") || a.matches("canonical/Mutable"))
                    && (b.matches("canonical/Readonly") || b.matches("canonical/Mutable")))
        }
        fn type_param_variance(
            &self,
            internal: TypeName,
            _index: usize,
        ) -> crate::types::TypeVariance {
            if internal.matches("app/Sink") {
                crate::types::TypeVariance::In
            } else if internal.matches("kotlin/collections/List")
                || internal.matches("kotlin/collections/Iterable")
                || internal.matches("kotlin/Function")
                || internal.matches("app/Source")
            {
                crate::types::TypeVariance::Out
            } else {
                crate::types::TypeVariance::Invariant
            }
        }
        fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
            match lower.kind() {
                TyKind::Obj(owner, arguments)
                    if owner.matches("kotlin/collections/MutableList") =>
                {
                    Ty::obj_args("kotlin/collections/List", arguments.as_slice())
                }
                _ => lower,
            }
        }
    }

    fn ok(sub: Ty, sup: Ty) -> bool {
        is_assignable(&TyCtx::new(), &Fake, sub, sup)
    }
    fn s(n: &str) -> Ty {
        Ty::obj(n)
    }
    fn g(n: &str, args: &[Ty]) -> Ty {
        Ty::obj_args(n, args)
    }

    #[test]
    fn identity_and_error_and_nothing() {
        assert!(ok(Ty::Int, Ty::Int));
        assert!(ok(s("app/Dog"), s("app/Dog")));
        assert!(ok(Ty::Error, Ty::Int));
        assert!(ok(Ty::Int, Ty::Error));
        assert!(ok(Ty::Nothing, s("app/Dog")));
        assert!(ok(Ty::Nothing, Ty::Int));
    }

    #[test]
    fn an_intersection_is_the_set_of_its_components() {
        let forward = Ty::intersection(&[s("app/Dog"), s("app/Pet")]);
        let reverse = Ty::intersection(&[s("app/Pet"), s("app/Dog")]);
        assert_ne!(forward, reverse, "each keeps the order it was built in");
        assert!(ok(forward, reverse) && ok(reverse, forward));
        let invariant = |argument| g("kotlin/collections/MutableList", &[argument]);
        assert!(ok(invariant(forward), invariant(reverse)));
        assert!(!ok(invariant(forward), invariant(s("app/Dog"))));
        // A nested intersection is compared as a set as well, and a component of one side never
        // stands for two components of the other.
        let boxed = |argument| g("app/Box", &[argument]);
        let nested = Ty::intersection(&[boxed(forward), s("app/Cat")]);
        let permuted = Ty::intersection(&[s("app/Cat"), boxed(reverse)]);
        assert!(ok(invariant(nested), invariant(permuted)));
        let other = Ty::intersection(&[boxed(reverse), s("app/Bird")]);
        assert!(!ok(invariant(nested), invariant(other)));
        assert!(!ok(invariant(other), invariant(nested)));
    }

    #[test]
    fn nullability() {
        assert!(ok(Ty::Null, Ty::nullable(s("app/Dog"))));
        assert!(!ok(Ty::Null, s("app/Dog")));
        assert!(ok(s("app/Dog"), Ty::nullable(s("app/Dog"))));
        assert!(ok(s("app/Dog"), Ty::nullable(s("app/Animal"))));
        assert!(!ok(Ty::nullable(s("app/Dog")), s("app/Dog")));
        assert!(ok(
            Ty::nullable(s("app/Dog")),
            Ty::nullable(s("app/Animal"))
        ));

        let parameter = Ty::ty_param("T", Ty::nullable(s("kotlin/Any")));
        assert!(ok(parameter, Ty::nullable(parameter)));
        assert!(ok(parameter, Ty::nullable(s("kotlin/Any"))));
        assert!(ok(Ty::nullable(parameter), Ty::nullable(s("kotlin/Any"))));
        assert!(!ok(parameter, s("kotlin/Any")));
        assert!(!ok(Ty::nullable(parameter), parameter));
    }

    #[test]
    fn java_platform_type_is_flexible_between_non_null_and_nullable_bounds() {
        let dog = s("app/Dog");
        let animal = s("app/Animal");
        let platform_dog = Ty::platform_nullable(dog);
        assert!(ok(platform_dog, dog));
        assert!(ok(platform_dog, Ty::nullable(dog)));
        assert!(ok(platform_dog, animal));
        assert!(ok(dog, platform_dog));
        assert!(ok(Ty::nullable(dog), platform_dog));
        assert!(ok(Ty::Null, platform_dog));
        assert!(ok(
            Ty::array(dog),
            Ty::platform_nullable(Ty::array(platform_dog))
        ));

        let platform_array =
            Ty::platform_nullable(g("kotlin/Array", &[Ty::platform_nullable(Ty::Int)]));
        assert!(ok(platform_array, g("kotlin/Array", &[Ty::Int])));
        assert!(ok(
            platform_array,
            Ty::nullable(g("kotlin/Array", &[Ty::out_projection(Ty::Int)],)),
        ));
        assert!(ok(
            g("kotlin/Array", &[Ty::out_projection(Ty::Int)]),
            platform_array,
        ));
    }

    #[test]
    fn primitives_exact_no_widening() {
        assert!(ok(Ty::Int, Ty::Int));
        assert!(!ok(Ty::Int, Ty::Long));
        assert!(!ok(Ty::Byte, Ty::Int));
        // Boxing to Any.
        assert!(ok(Ty::Int, s("kotlin/Any")));
        // A reference is never assignable to a primitive.
        assert!(!ok(s("app/Dog"), Ty::Int));
    }

    #[test]
    fn reference_subtyping() {
        assert!(ok(s("app/Dog"), s("app/Animal")));
        assert!(ok(s("app/Dog"), s("kotlin/Any")));
        assert!(!ok(s("app/Animal"), s("app/Dog")));
        assert!(ok(Ty::String, s("kotlin/CharSequence")));
        assert!(ok(Ty::Int, s("kotlin/Number")));
    }

    #[test]
    fn function_type_reaches_its_provider_neutral_function_supertype() {
        struct FunctionOracle;

        impl TypeOracle for FunctionOracle {
            fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
                match ty.non_null().kind() {
                    TyKind::Fun(signature) => {
                        vec![Ty::obj_args("kotlin/Function", &[signature.ret])]
                    }
                    _ => Vec::new(),
                }
            }
        }

        let function = Ty::fun(vec![Ty::Int], Ty::String);
        let semantic_supertype = Ty::obj_args("kotlin/Function", &[Ty::String]);
        assert_eq!(
            applied_supertype(&FunctionOracle, function, semantic_supertype),
            Some(semantic_supertype),
        );
    }

    #[test]
    fn id_class_aliases_match_through_assignability() {
        assert!(ok(s("canonical/Mutable"), s("canonical/Readonly")));
    }

    #[test]
    fn generic_covariance() {
        assert!(ok(
            g("kotlin/collections/List", &[Ty::Int]),
            g("kotlin/collections/Iterable", &[Ty::Int])
        ));
        // Covariant read position: List<Int> <: Iterable<Any>.
        assert!(ok(
            g("kotlin/collections/List", &[Ty::Int]),
            g("kotlin/collections/Iterable", &[s("kotlin/Any")])
        ));
        // Nested: List<List<Int>> <: Iterable<Iterable<Any>>.
        assert!(ok(
            g(
                "kotlin/collections/List",
                &[g("kotlin/collections/List", &[Ty::Int])]
            ),
            g(
                "kotlin/collections/Iterable",
                &[g("kotlin/collections/Iterable", &[s("kotlin/Any")])]
            )
        ));
        // Element mismatch (the reduction-family case): Iterable<Double> is NOT <: Iterable<Int>.
        assert!(!ok(
            g("kotlin/collections/Iterable", &[Ty::Double]),
            g("kotlin/collections/Iterable", &[Ty::Int])
        ));
        assert!(ok(
            g("kotlin/collections/MutableList", &[Ty::Int]),
            g("kotlin/collections/List", &[Ty::Int])
        ));
    }

    #[test]
    fn generic_supertype_is_applied_before_target_variance() {
        assert!(ok(
            g("app/Exact", &[Ty::String]),
            g("app/Source", &[s("kotlin/Any")])
        ));
    }

    #[test]
    fn applied_generic_arguments_must_have_matching_arity() {
        let raw = g("app/Box", &[]);
        let one = g("app/Box", &[Ty::String]);
        let two = g("app/Box", &[Ty::String, Ty::Int]);
        for (sub, sup) in [(raw, one), (one, two), (two, one)] {
            assert!(!ok(sub, sup), "mismatched applications: {sub:?} <: {sup:?}");
        }
        assert!(!ok(
            g("app/Exact", &[Ty::String]),
            g("app/Source", &[Ty::String, Ty::Int])
        ));
        assert!(!ok(
            g("app/Exact", &[Ty::String, Ty::Int]),
            g("app/Source", &[Ty::String])
        ));
        assert!(ok(one, one));
        // Raw targets deliberately query class ownership, not generic assignability.
        assert!(ok(one, raw));
    }

    #[test]
    fn not_null_java_array_accepts_covariant_upper_bound() {
        let element = Ty::platform_nullable(Ty::String);
        let java = Ty::mutability_flexible(g("kotlin/Array", &[element]));
        let covariant = g("kotlin/Array", &[Ty::out_projection(Ty::String)]);
        let invariant = g("kotlin/Array", &[Ty::String]);
        assert!(
            ok(covariant, java),
            "Array<out String> overrides the Java array"
        );
        assert!(
            ok(invariant, java),
            "Array<String> is the invariant lower bound"
        );
        assert!(
            ok(java, covariant),
            "the Java array is usable as Array<out String>"
        );
        assert!(
            !ok(covariant, g("kotlin/Array", &[element])),
            "a Kotlin array stays invariant"
        );
        assert!(!ok(
            g("kotlin/Array", &[Ty::out_projection(s("kotlin/Any"))]),
            java
        ));
    }

    #[test]
    fn platform_collection_target_accepts_its_read_only_upper_bound() {
        assert!(ok(
            g("kotlin/collections/List", &[Ty::String]),
            Ty::platform_nullable(g(
                "kotlin/collections/MutableList",
                &[Ty::platform_nullable(Ty::String)],
            )),
        ));
    }

    #[test]
    fn invariant_argument_accepts_the_read_only_face_of_a_platform_collection() {
        let read_only = g("kotlin/collections/List", &[Ty::String]);
        let flexible = Ty::platform_nullable(g(
            "kotlin/collections/MutableList",
            &[Ty::platform_nullable(Ty::String)],
        ));
        assert!(ok(g("app/Box", &[read_only]), g("app/Box", &[flexible])));
        assert!(!ok(
            g("app/Box", &[read_only]),
            g(
                "app/Box",
                &[g("kotlin/collections/MutableList", &[Ty::String])]
            ),
        ));
    }

    #[test]
    fn invariant_star_projection_accepts_a_nullable_bounded_argument() {
        let parameter = Ty::ty_param("T", Ty::nullable(s("kotlin/Any")));
        assert!(ok(
            g("app/Box", &[parameter]),
            g(
                "app/Box",
                &[Ty::out_projection(Ty::nullable(s("kotlin/Any")))]
            )
        ));
    }

    #[test]
    fn f_bounded_star_projection_captures_its_self_type() {
        let data = Ty::ty_param("D", s("kotlin/Any"));
        let self_reference = Ty::ty_param("S", s("kotlin/Any"));
        let self_bound = g("app/Entity", &[data, self_reference]);

        assert!(ok(
            g("app/EntityImpl", &[data]),
            g("app/Entity", &[data, Ty::star_projection(self_bound)])
        ));
    }

    #[test]
    fn a_star_projection_contains_every_argument_whatever_bound_it_carries() {
        // A classpath `Frame<*>` read from `@Metadata` carries the decoder's `Any?` bound; a written
        // `Frame<*>` carries the declared parameter bound. They are one type.
        let read = g(
            "app/Frame",
            &[Ty::star_projection(Ty::nullable(s("kotlin/Any")))],
        );
        let written = g("app/Frame", &[Ty::star_projection(s("app/Animal"))]);
        assert!(ok(read, written));
        assert!(ok(written, read));
        assert!(ok(g("app/Box", &[read]), g("app/Box", &[written])));
        assert!(ok(g("app/Frame", &[s("app/Dog")]), written));
        assert!(!ok(g("app/Box", &[s("app/Dog")]), written));
    }

    #[test]
    fn invariant_type_argument_requires_a_binding_not_a_wildcard() {
        let variable = Ty::ty_param("T", s("kotlin/Any"));
        let generic = g("app/Box", &[variable]);
        let concrete = g("app/Box", &[Ty::String]);

        assert!(!is_assignable(&TyCtx::new(), &Fake, generic, concrete));
        assert!(!is_assignable(&TyCtx::new(), &Fake, concrete, generic));
        assert!(is_assignable(
            &TyCtx::new().with_var("T", Ty::String),
            &Fake,
            generic,
            concrete
        ));

        let sink_of_any = g("app/Sink", &[s("kotlin/Any")]);
        let sink_of_variable = g("app/Sink", &[variable]);
        assert!(is_assignable(
            &TyCtx::new(),
            &Fake,
            sink_of_any,
            sink_of_variable
        ));
        assert!(!is_assignable(
            &TyCtx::new(),
            &Fake,
            g("app/Anonymous", &[variable]),
            g("app/Box", &[s("kotlin/Any")])
        ));
    }

    #[test]
    fn function_variance() {
        // (Animal) -> Dog  <:  (Dog) -> Animal   [param contravariant, ret covariant]
        let sub = Ty::fun(vec![s("app/Animal")], s("app/Dog"));
        let sup = Ty::fun(vec![s("app/Dog")], s("app/Animal"));
        assert!(ok(sub, sup));
        assert!(!ok(sup, sub));
        assert!(ok(
            Ty::fun(Vec::new(), Ty::Nothing),
            Ty::fun(Vec::new(), Ty::nullable(s("kotlin/Any")))
        ));
        // arity mismatch
        assert!(!ok(
            Ty::fun(vec![], Ty::Int),
            Ty::fun(vec![Ty::Int], Ty::Int)
        ));
    }

    /// A function type is a `kotlin.Function<R>` for its OWN result `R`, not for every `R`. Reaching
    /// `Function` in the hierarchy is not enough: the argument must match too, covariantly, since
    /// `Function` is declared `Function<out R>`. Without the argument check `(Int) -> String` was
    /// assignable to `Function<Int>`, a program kotlinc rejects with an argument type mismatch.
    #[test]
    fn a_function_type_is_a_function_of_its_own_result() {
        let lambda = Ty::fun(vec![Ty::Int], s("kotlin/String"));
        let function = |result: Ty| Ty::obj_args("kotlin/Function", &[result]);

        assert!(ok(lambda, function(s("kotlin/String"))), "its own result");
        assert!(
            ok(lambda, function(s("kotlin/Any"))),
            "a supertype of it: `out R`"
        );
        assert!(
            ok(lambda, s("kotlin/Any")),
            "a function type is still an `Any`"
        );
        assert!(
            ok(lambda, function(s("kotlin/CharSequence"))),
            "String is a CharSequence: `out R` admits a supertype of the result"
        );
        assert!(!ok(lambda, function(Ty::Int)), "an unrelated result");
    }

    #[test]
    fn array_invariance() {
        assert!(!ok(Ty::array(s("app/Dog")), Ty::array(s("app/Animal"))));
        assert!(!ok(Ty::array(s("app/Animal")), Ty::array(s("app/Dog"))));
    }

    #[test]
    fn type_variables() {
        // T with bound CharSequence: String <: T (via bound), and T <: Any.
        let cx = TyCtx::new().with_var("T", s("kotlin/CharSequence"));
        let tv = Ty::ty_param("T", s("kotlin/CharSequence"));
        assert!(is_assignable(&cx, &Fake, Ty::String, tv));
        assert!(is_assignable(&cx, &Fake, tv, s("kotlin/Any")));
        // A bound constrains T but is not a binding: Dog <: Any does not prove Dog <: T.
        let tv2 = Ty::ty_param("T", s("kotlin/Any"));
        assert!(!is_assignable(&TyCtx::new(), &Fake, s("app/Dog"), tv2));
        // A bound that rejects: Int is not <: T:CharSequence.
        assert!(!is_assignable(&cx, &Fake, Ty::Int, tv));

        // Nullability of a bound does not turn it into a binding either.
        let nullable_tv = Ty::ty_param("N", Ty::nullable(s("kotlin/Any")));
        assert!(!is_assignable(
            &TyCtx::new(),
            &Fake,
            Ty::nullable(s("app/Dog")),
            nullable_tv
        ));
        let nonnull_tv = Ty::ty_param("N", s("kotlin/Any"));
        assert!(!is_assignable(
            &TyCtx::new(),
            &Fake,
            Ty::nullable(s("app/Dog")),
            nonnull_tv
        ));

        let result = Ty::ty_param("R", Ty::nullable(s("kotlin/Any")));
        let derived = Ty::ty_param("T", result);
        assert!(is_assignable(&TyCtx::new(), &Fake, derived, result));
        assert!(!is_assignable(&TyCtx::new(), &Fake, result, derived));
        assert!(!is_assignable(&TyCtx::new(), &Fake, Ty::Null, result));
        assert!(!is_assignable(&TyCtx::new(), &Fake, Ty::Null, derived));
        assert!(is_assignable(
            &TyCtx::new(),
            &Fake,
            Ty::Null,
            Ty::nullable(derived)
        ));
    }

    #[test]
    fn a_capture_is_bounded_by_its_projection_and_equal_only_to_itself() {
        use crate::types::CaptureId;
        let any = s("kotlin/Any");
        let nullable_any = Ty::nullable(any);
        let star = Ty::star_projection(nullable_any);
        let first = Ty::captured(CaptureId(1), star, nullable_any);
        let second = Ty::captured(CaptureId(2), star, nullable_any);
        let ok = |sub, sup| is_assignable(&TyCtx::new(), &Fake, sub, sup);
        assert!(ok(first, first));
        assert!(!ok(first, second), "two captures of one star are unrelated");
        assert!(ok(first, nullable_any));
        assert!(!ok(first, any), "the upper bound admits null");
        assert!(ok(first, Ty::nullable(first)));
        assert!(
            !ok(Ty::String, first),
            "a star capture has no lower bound a value could meet"
        );
        assert!(ok(Ty::Nothing, first));

        let written = Ty::captured(CaptureId(3), Ty::in_projection(Ty::String), nullable_any);
        assert!(ok(Ty::String, written), "`in String` admits a String");
        assert!(!ok(Ty::Int, written));
        assert!(ok(written, nullable_any));

        let nullable_written = Ty::captured(
            CaptureId(4),
            Ty::in_projection(Ty::nullable(Ty::String)),
            nullable_any,
        );
        assert!(ok(Ty::Null, nullable_written), "`in String?` admits null");
        assert!(!ok(Ty::Null, written), "`in String` does not");
    }

    #[test]
    fn value_class_is_not_assignable_to_its_storage_type() {
        assert!(!ok(s("app/Aid"), Ty::String));
        assert!(!ok(s("app/Aid"), s("kotlin/String")));
    }

    /// `T & Any` left by substituting a nullable binding and the compact `T` whose occurrence bound
    /// excludes null are one type argument. A different parameter, or the same parameter while its
    /// bound still admits null, is not.
    #[test]
    fn substituted_definitely_non_null_matches_only_its_non_null_bounded_parameter() {
        let nullable_any = Ty::nullable(s("kotlin/Any"));
        let wrapped = Ty::ty_param("T", nullable_any).contributed_through_nullable_formal();
        let compact = Ty::ty_param("T", nullable_any).definitely_non_null();
        assert!(matches!(wrapped.kind(), TyKind::DefinitelyNotNull(_)));
        assert!(matches!(compact.kind(), TyKind::TyParam(..)));
        assert!(same_flexible_type(wrapped, compact));
        assert!(same_flexible_type(compact, wrapped));
        assert!(same_flexible_type(wrapped, wrapped));

        let other_wrapped = Ty::ty_param("U", nullable_any).contributed_through_nullable_formal();
        assert!(!same_flexible_type(wrapped, other_wrapped));
        assert!(!same_flexible_type(
            wrapped,
            Ty::ty_param("U", s("kotlin/Any"))
        ));
        assert!(!same_flexible_type(
            Ty::ty_param("U", s("kotlin/Any")),
            wrapped
        ));
        assert!(!same_flexible_type(
            wrapped,
            Ty::ty_param("T", nullable_any)
        ));
        assert!(!same_flexible_type(
            Ty::ty_param("T", nullable_any),
            wrapped
        ));
        // A declaration-owned `T & Any` is the compact parameter. As a type argument it remains
        // one argument with `T`, including inside an invariant type argument.
        let source = crate::types::declaration_type_parameter(1, 2, 3, 0, "T");
        let plain = Ty::ty_param(source, nullable_any);
        let compact = plain.definitely_non_null();
        assert!(same_flexible_type(compact, plain));
        assert!(same_flexible_type(plain, compact));
        assert!(same_flexible_type(
            Ty::obj_args("app/Box", &[compact]),
            Ty::obj_args("app/Box", &[plain]),
        ));
        // A declaration-shape comparison keeps the two faces apart, whatever the parameter's
        // identity: a canonicalized slot and a source parameter alike.
        let slot =
            crate::types::ty_canonicalize_params(plain, &[crate::types::TyParamName::new(source)]);
        let compact_slot = slot.definitely_non_null();
        for (plain, compact) in [(plain, compact), (slot, compact_slot)] {
            assert!(!same_declaration_shape(compact, plain));
            assert!(!same_declaration_shape(plain, compact));
            assert!(!same_declaration_shape(
                Ty::obj_args("app/Box", &[compact]),
                Ty::obj_args("app/Box", &[plain]),
            ));
            assert!(same_declaration_shape(plain, plain));
            assert!(same_declaration_shape(compact, compact));
        }
        assert!(same_flexible_type(compact_slot, slot));

        // Two declarations of `T : Comparable<T>` carry different bound types. They remain one
        // parameter because both bounds exclude null.
        let comparable_of_nullable =
            Ty::obj_args("kotlin/Comparable", &[Ty::ty_param("T", nullable_any)]);
        let comparable_of_non_null =
            Ty::obj_args("kotlin/Comparable", &[Ty::ty_param("T", s("kotlin/Any"))]);
        assert_ne!(comparable_of_nullable, comparable_of_non_null);
        assert!(same_flexible_type(
            Ty::ty_param("T", comparable_of_nullable),
            Ty::ty_param("T", comparable_of_non_null),
        ));
    }
}
