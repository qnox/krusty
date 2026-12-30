//! Subtype proof over authenticated caller formals and explicit class evidence.

use super::klib_types::KlibTypeParameters;
use crate::assignable::{is_subtype, TyCtx, TypeOracle};
use crate::types::{Ty, TyKind, TypeName, TypeVariance};

struct NoClassEvidence;

impl TypeOracle for NoClassEvidence {
    fn direct_supertypes(&self, _ty: Ty) -> Vec<Ty> {
        Vec::new()
    }
}

struct CallerBounds<'a> {
    classes: &'a dyn TypeOracle,
    parameters: &'a KlibTypeParameters,
}

impl TypeOracle for CallerBounds<'_> {
    fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
        self.classes.direct_supertypes(ty)
    }
    fn same_class_name(&self, left: TypeName, right: TypeName) -> bool {
        self.classes.same_class_name(left, right)
    }
    fn type_param_variance(&self, owner: TypeName, index: usize) -> TypeVariance {
        self.classes.type_param_variance(owner, index)
    }
    fn type_param_upper_bounds(&self, owner: TypeName, index: usize) -> Vec<Ty> {
        self.classes.type_param_upper_bounds(owner, index)
    }
    fn platform_flexible_upper_bound(&self, lower: Ty) -> Ty {
        self.classes.platform_flexible_upper_bound(lower)
    }
    fn type_variable_bounds(&self, name: &str) -> Vec<Ty> {
        match self.parameters.declared_bounds(name) {
            // Even an empty vector is known declaration evidence (the implicit Any? bound).
            Some(bounds) => bounds.to_vec(),
            None => self.classes.type_variable_bounds(name),
        }
    }
}

pub(super) fn satisfies(
    classes: Option<&dyn TypeOracle>,
    parameters: &KlibTypeParameters,
    argument: Ty,
    bound: Ty,
) -> bool {
    let oracle = CallerBounds {
        classes: classes.unwrap_or(&NoClassEvidence),
        parameters,
    };
    is_subtype(&TyCtx::new(), &oracle, argument, bound)
}

/// Ordinary conversions require the calling compilation's explicit class model. Without it,
/// preserve identity only; an absent model must not manufacture hierarchy evidence.
pub(super) fn ordinary_subtype(
    classes: Option<&dyn TypeOracle>,
    parameters: &KlibTypeParameters,
    sub: Ty,
    sup: Ty,
) -> bool {
    sub == sup || classes.is_some_and(|classes| satisfies(Some(classes), parameters, sub, sup))
}

/// The declared upper bounds of `owner`'s type parameter at `index`, from the calling
/// compilation's class model. Without the model no bound is known.
pub(super) fn classifier_parameter_bounds(
    classes: Option<&dyn TypeOracle>,
    owner: TypeName,
    index: usize,
) -> Vec<Ty> {
    classes.map_or_else(Vec::new, |classes| {
        classes.type_param_upper_bounds(owner, index)
    })
}

/// The declared variance of `owner`'s type parameter at `index`, from the calling compilation's
/// class model. Without the model a parameter is invariant, the variance that restates nothing.
pub(super) fn classifier_parameter_variance(
    classes: Option<&dyn TypeOracle>,
    owner: TypeName,
    index: usize,
) -> TypeVariance {
    classes.map_or(TypeVariance::Invariant, |classes| {
        classes.type_param_variance(owner, index)
    })
}

/// Whether `left` and `right` are one type once every projection that only restates its
/// parameter's declaration-site variance is dropped: `Iterator<out T>` is `Iterator<T>` because
/// `Iterator` declares its parameter `out`. A star in that covariant slot likewise reads its
/// checked upper bound, and one in a contravariant slot reads `Nothing`, the lower bound it admits
/// (`Continuation<in T>` through a `Task<*>` is `Continuation<Nothing>`); an invariant slot retains
/// the existential projection.
/// Without the class model only identity is proven.
pub(super) fn same_type(classes: Option<&dyn TypeOracle>, left: Ty, right: Ty) -> bool {
    left == right
        || classes.is_some_and(|classes| {
            without_restated_variance(classes, left, Flow::Read)
                == without_restated_variance(classes, right, Flow::Read)
        })
}

/// Whether `left` and `right` have one runtime representation: one classifier and arity whose type
/// arguments differ in anything the targets erase (`Box<out Any>` and `Box<Any>`, `KClass<*>` and
/// `KClass<out Any>`, `SegmentOrClosed<Segment<*>>` and `SegmentOrClosed<ChannelSegment<E>>`, the
/// differences a producer leaves uncast). The arguments of an array stay part of its representation.
///
/// This is not `same_type`: dropping `out` from an invariant slot changes what the type admits, so
/// the two are different types. What makes the dropped projection harmless to a value is that every
/// class argument is erased on all three targets, so a value of one type is a value of the other
/// with no conversion. The check compares the rest of the shape (classifier, nullability, function
/// kind and arity), and a caller that needs the types to be one type asks `same_type`.
pub(super) fn same_representation(left: Ty, right: Ty) -> bool {
    if left == right {
        return true;
    }
    match (left.kind(), right.kind()) {
        (TyKind::Nullable(left), TyKind::Nullable(right)) => same_representation(left, right),
        (TyKind::Fun(left), TyKind::Fun(right)) => {
            left.params.len() == right.params.len()
                && left.context_count == right.context_count
                && left.has_receiver == right.has_receiver
                && left.suspend == right.suspend
                && left
                    .params
                    .iter()
                    .zip(right.params.iter())
                    .all(|(left, right)| same_representation(*left, *right))
                && same_representation(left.ret, right.ret)
        }
        (TyKind::Obj(left_name, left_args), TyKind::Obj(right_name, right_args)) => {
            left_name == right_name
                && left_args.len() == right_args.len()
                // An array's element type is its runtime class on the JVM; every other class
                // argument is erased on all targets, so its instantiations share one representation.
                && (!left_name.matches("kotlin/Array")
                    || left_args
                        .iter()
                        .zip(right_args.iter())
                        .all(|(left, right)| {
                            matches!(left.kind(), TyKind::StarProjection(_))
                                || matches!(right.kind(), TyKind::StarProjection(_))
                                || same_representation(without_out(*left), without_out(*right))
                        }))
        }
        _ => false,
    }
}

fn without_out(argument: Ty) -> Ty {
    match argument.kind() {
        TyKind::OutProjection(inner) => inner,
        _ => argument,
    }
}

/// Which bound a projection reads as at a position of the type: kotlinc approximates a captured
/// star to its upper bound where the type is read and to its lower bound where the type is
/// written, which a contravariant slot's argument is (`CancellableContinuation<in T>` through a
/// `ReceiveCatching<*>` is `CancellableContinuation<ChannelResult<Nothing>>`, the star nested in
/// `ChannelResult<out T>` reading as `Nothing` as the slot's own star does).
#[derive(Clone, Copy)]
enum Flow {
    Read,
    Write,
}

impl Flow {
    fn through(self, variance: TypeVariance) -> Flow {
        match (self, variance) {
            (Flow::Read, TypeVariance::In) => Flow::Write,
            (Flow::Write, TypeVariance::In) => Flow::Read,
            (flow, _) => flow,
        }
    }
}

fn without_restated_variance(classes: &dyn TypeOracle, ty: Ty, flow: Flow) -> Ty {
    match ty.kind() {
        TyKind::Nullable(inner) => Ty::nullable(without_restated_variance(classes, inner, flow)),
        TyKind::InProjection(inner) => {
            Ty::in_projection(without_restated_variance(classes, inner, flow))
        }
        TyKind::OutProjection(inner) => {
            Ty::out_projection(without_restated_variance(classes, inner, flow))
        }
        TyKind::Obj(owner, arguments) if !arguments.is_empty() => {
            let arguments = arguments
                .iter()
                .enumerate()
                .map(|(index, &argument)| {
                    let variance = classes.type_param_variance(owner, index);
                    // Only a star is a capture whose approximation depends on the position's flow;
                    // an explicit projection that restates the slot's declared variance is the
                    // same type in any position.
                    let argument = match (argument.kind(), variance, flow) {
                        (TyKind::OutProjection(inner), TypeVariance::Out, _)
                        | (TyKind::InProjection(inner), TypeVariance::In, _)
                        | (TyKind::StarProjection(inner), TypeVariance::Out, Flow::Read)
                        | (TyKind::StarProjection(inner), TypeVariance::In, Flow::Write) => inner,
                        (TyKind::StarProjection(_), TypeVariance::Out, Flow::Write)
                        | (TyKind::StarProjection(_), TypeVariance::In, Flow::Read)
                        | (TyKind::OutProjection(_), TypeVariance::In, _) => {
                            argument.contributed_to_in_projection()
                        }
                        // An invariant slot's star reads its bound as `out` does, so the
                        // two spellings of that one projection are one type.
                        (TyKind::StarProjection(inner), TypeVariance::Invariant, _) => {
                            Ty::out_projection(inner)
                        }
                        _ => argument,
                    };
                    without_restated_variance(classes, argument, flow.through(variance))
                })
                .collect::<Vec<_>>();
            Ty::obj_args_name(owner, &arguments)
        }
        _ => ty,
    }
}

/// Binds the formals of a generic declaration by reading the type its call serializes against the
/// declared result: `AtomicArray<T>` written as `AtomicArray<Any?>` binds `T` to `Any?`.
///
/// A producer plugin that rewrites a body (atomicfu's `atomicArrayOfNulls`) leaves the call's type
/// arguments unset; kotlinc-native types such a call by its result. Only a formal the result names
/// is bound, only where the result's shape matches the declared one, and a formal the result binds
/// to two different types has no binding (`false`). A nullable `T?` binds `T` to the non-null type
/// of a nullable result; a non-null result cannot come from a `T?` and binds nothing (`false`).
pub(super) fn bind_formals_from_result(
    declared: Ty,
    actual: Ty,
    formals: &[crate::types::TyParamName],
    bindings: &mut crate::fx_hash::HashMap<crate::types::TyParamName, Ty>,
) -> bool {
    if let Some(name) = declared.non_null().ty_param_name() {
        let formal = crate::types::TyParamName::new(name);
        if formals.contains(&formal) {
            let value = if declared.is_nullable() {
                if !actual.is_nullable() {
                    return false;
                }
                actual.non_null()
            } else {
                actual
            };
            return *bindings.entry(formal).or_insert(value) == value;
        }
    }
    if declared.is_nullable() != actual.is_nullable() {
        return false;
    }
    match (
        declared.non_null().obj_parts(),
        actual.non_null().obj_parts(),
    ) {
        (Some((declared_class, declared_arguments)), Some((actual_class, actual_arguments))) => {
            declared_class == actual_class
                && declared_arguments.len() == actual_arguments.len()
                && declared_arguments
                    .iter()
                    .zip(actual_arguments)
                    .all(|(declared, actual)| {
                        bind_formals_from_result(*declared, *actual, formals, bindings)
                    })
        }
        _ => declared == actual,
    }
}

/// The type a type argument that no result names binds to: the formal's erasure. That is the
/// implicit `Any?` for a formal with no declared bound, and the one declared bound otherwise, with
/// each type parameter it names as a direct argument erased to a star (`S : Segment<S>` erases to
/// `Segment<*>`). A formal with several bounds, or whose bound names a type parameter any other
/// way, has no single erasure here.
pub(super) fn unnamed_formal_erasure(bounds: &[Ty]) -> Option<Ty> {
    let any = Ty::nullable(Ty::obj("kotlin/Any"));
    let [bound] = bounds else {
        return bounds.is_empty().then_some(any);
    };
    if !crate::types::ty_mentions_any_param(*bound) {
        return Some(*bound);
    }
    let (class, arguments) = bound.obj_parts()?;
    let arguments = arguments
        .iter()
        .map(|argument| {
            if !crate::types::ty_mentions_any_param(*argument) {
                Some(*argument)
            } else {
                argument.ty_param_name().map(|_| Ty::star_projection(any))
            }
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Ty::obj_args_name(class, &arguments))
}

/// Bind the formals that the operands' own serialized types determine, as kotlinc infers a
/// type argument it is not given from the arguments the call passes. An operand of another shape
/// than its declared parameter, or one that names a formal itself, binds nothing; a formal already
/// bound keeps its binding.
pub(super) fn bind_formals_from_operands(
    declared: &[Ty],
    actual: &[Option<Ty>],
    formals: &[crate::types::TyParamName],
    bindings: &mut crate::fx_hash::HashMap<crate::types::TyParamName, Ty>,
) {
    for (&declared, actual) in declared.iter().zip(actual) {
        let Some(actual) = *actual else { continue };
        let mut operand = crate::fx_hash::HashMap::default();
        if !bind_formals_from_result(declared, actual, formals, &mut operand) {
            continue;
        }
        for (formal, value) in operand {
            if !names_a_formal(value, formals) {
                bindings.entry(formal).or_insert(value);
            }
        }
    }
}

/// Whether `ty` is, or applies a class to, one of the callee's own `formals`.
pub(super) fn names_a_formal(ty: Ty, formals: &[crate::types::TyParamName]) -> bool {
    ty.ty_param_name()
        .is_some_and(|name| formals.contains(&crate::types::TyParamName::new(name)))
        || ty
            .non_null()
            .type_args()
            .iter()
            .any(|&argument| names_a_formal(argument, formals))
}

/// Whether `ty` is held as a reference on every target: a function type, or a class that is neither
/// a primitive nor a value class, so its nullable and non-null values share one representation.
pub(super) fn held_as_reference(source: &dyn crate::symbol_source::SymbolSource, ty: Ty) -> bool {
    let ty = ty.non_null();
    ty.is_fun()
        || ty.obj_internal().is_some()
            && ty.scalar_value_repr().is_none()
            && ty
                .obj_internal()
                .and_then(|name| source.classifier(name))
                .is_some_and(|class| class.value_underlying.is_none())
}

/// Whether `actual` and `expected` are the same type but for their type arguments, and so erase to
/// one class: the same class, or function types of the same shape. A producer plugin that
/// rewrites a body types a value by its erased use (an atomicfu property reference is a
/// `KMutableProperty0<Any?>` where a `KMutableProperty0<Segment<*>>` is expected), and
/// kotlinc-native passes such a reference on unchanged.
pub(super) fn differs_only_in_type_arguments(actual: Ty, expected: Ty) -> bool {
    if actual == expected || actual.is_nullable() != expected.is_nullable() {
        return false;
    }
    erases_alike(actual.non_null(), expected.non_null())
}

fn erases_alike(actual: Ty, expected: Ty) -> bool {
    match (actual.kind(), expected.kind()) {
        (TyKind::Obj(actual, _), TyKind::Obj(expected, _)) => actual == expected,
        (TyKind::Fun(actual), TyKind::Fun(expected)) => {
            actual.params.len() == expected.params.len()
                && actual.context_count == expected.context_count
                && actual.has_receiver == expected.has_receiver
                && actual.suspend == expected.suspend
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unnamed_formal_binds_to_its_one_closed_bound() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let number = Ty::obj("kotlin/Number");
        let comparable = Ty::obj("kotlin/Comparable");
        assert_eq!(unnamed_formal_erasure(&[]), Some(any));
        assert_eq!(unnamed_formal_erasure(&[number]), Some(number));
        assert_eq!(unnamed_formal_erasure(&[number, comparable]), None);
        let formal = Ty::ty_param("T", any);
        assert_eq!(
            unnamed_formal_erasure(&[Ty::obj_args("kotlin/Comparable", &[formal])]),
            Some(Ty::obj_args(
                "kotlin/Comparable",
                &[Ty::star_projection(any)]
            ))
        );
        assert_eq!(
            unnamed_formal_erasure(&[Ty::obj_args(
                "kotlin/Comparable",
                &[Ty::obj_args("kotlin/collections/List", &[formal])]
            )]),
            None
        );
    }

    #[test]
    fn types_differing_only_in_type_arguments_erase_alike() {
        let property = |argument| Ty::obj_args("kotlin/reflect/KMutableProperty0", &[argument]);
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let segment = Ty::obj("kotlinx/coroutines/internal/Segment");
        let actual = Ty::fun(vec![], property(any));
        let expected = Ty::fun(vec![], property(segment));
        assert!(differs_only_in_type_arguments(actual, expected));
        assert!(differs_only_in_type_arguments(
            property(any),
            property(segment)
        ));
        assert!(!differs_only_in_type_arguments(actual, actual));
        assert!(!differs_only_in_type_arguments(
            property(any),
            Ty::nullable(property(segment))
        ));
        assert!(differs_only_in_type_arguments(
            Ty::fun(vec![Ty::Int], property(any)),
            Ty::fun(vec![segment], segment)
        ));
        assert!(!differs_only_in_type_arguments(
            Ty::fun(vec![], property(any)),
            Ty::fun(vec![Ty::Int], property(any))
        ));
        assert!(!differs_only_in_type_arguments(
            Ty::fun(vec![], property(any)),
            Ty::fun_suspend(vec![], property(segment))
        ));
        assert!(!differs_only_in_type_arguments(property(any), segment));
    }

    #[test]
    fn a_function_value_is_held_as_a_reference_nullable_or_not() {
        let action = Ty::fun(vec![Ty::obj("kotlin/Any")], Ty::Unit);
        let source = crate::libraries::EmptySymbolSource;
        assert!(held_as_reference(&source, action));
        assert!(held_as_reference(&source, Ty::nullable(action)));
        assert!(!held_as_reference(&source, Ty::Int));
    }

    #[test]
    fn operands_bind_the_formals_a_result_leaves_free() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = crate::types::TyParamName::new("fixture/S");
        let s = Ty::ty_param("fixture/S", any);
        let formals = [formal];
        let segment = Ty::obj_args("fixture/ChannelSegment", &[Ty::ty_param("fixture/E", any)]);
        let bind = |declared: &[Ty], actual: &[Option<Ty>]| {
            let mut bindings = crate::fx_hash::HashMap::default();
            bind_formals_from_operands(declared, actual, &formals, &mut bindings);
            bindings.get(&formal).copied()
        };
        // `startFrom: S` passed a `ChannelSegment<E>` binds `S` to it, as kotlinc infers it.
        assert_eq!(
            bind(&[Ty::Long, s], &[Some(Ty::Long), Some(segment)]),
            Some(segment)
        );
        // An operand without a serialized type, or of another shape, binds nothing.
        assert_eq!(bind(&[s], &[None]), None);
        assert_eq!(
            bind(
                &[Ty::obj_args("fixture/Box", &[s])],
                &[Some(Ty::obj("fixture/Other"))]
            ),
            None
        );
        // An operand that names the formal itself binds nothing.
        assert_eq!(bind(&[s], &[Some(s)]), None);
    }

    #[test]
    fn a_result_binds_the_formals_it_names() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = crate::types::TyParamName::new("fixture/T");
        let t = Ty::ty_param("fixture/T", any);
        let formals = [formal];
        let bind = |declared: Ty, actual: Ty| {
            let mut bindings = crate::fx_hash::HashMap::default();
            let bound = bind_formals_from_result(declared, actual, &formals, &mut bindings);
            (bound, bindings.get(&formal).copied())
        };
        // `AtomicArray<T>` serialized as `AtomicArray<Any?>`, the atomicfu rewrite of
        // `atomicArrayOfNulls<Any?>`.
        let declared = Ty::obj_args("kotlin/concurrent/AtomicArray", &[t]);
        let written = Ty::obj_args("kotlin/concurrent/AtomicArray", &[any]);
        assert_eq!(bind(declared, written), (true, Some(any)));
        // The result's arguments may be non-null or nested.
        let string = Ty::String;
        assert_eq!(
            bind(
                Ty::obj_args("fixture/Box", &[Ty::obj_args("fixture/Box", &[t])]),
                Ty::obj_args("fixture/Box", &[Ty::obj_args("fixture/Box", &[string])]),
            ),
            (true, Some(string))
        );
        // `T?` takes the non-null type of a nullable result; a non-null result is no `T?`.
        assert_eq!(
            bind(Ty::nullable(t), Ty::nullable(string)),
            (true, Some(string))
        );
        assert_eq!(bind(Ty::nullable(t), string), (false, None));
        // Another class, another arity or a formal bound to two types binds nothing.
        assert!(!bind(declared, Ty::obj_args("fixture/Other", &[any])).0);
        assert!(!bind(declared, Ty::obj("kotlin/concurrent/AtomicArray")).0);
        assert!(
            !bind(
                Ty::obj_args("fixture/Pair", &[t, t]),
                Ty::obj_args("fixture/Pair", &[string, Ty::Int]),
            )
            .0
        );
        // A result that names no formal binds none.
        assert_eq!(bind(Ty::Int, Ty::Int), (true, None));
        assert!(!bind(Ty::Int, Ty::String).0);
    }

    #[test]
    fn an_out_projection_of_an_argument_does_not_change_the_representation() {
        let any = Ty::obj("kotlin/Any");
        let string = Ty::obj("kotlin/String");
        let holder = |argument| Ty::obj_args("fixture/Holder", &[argument]);
        let function = |result| Ty::fun_with_shape(vec![string], result, 0, false, false);
        assert!(same_representation(
            holder(Ty::out_projection(any)),
            holder(any)
        ));
        assert!(same_representation(
            Ty::nullable(holder(Ty::out_projection(any))),
            Ty::nullable(holder(any))
        ));
        assert!(same_representation(
            function(holder(Ty::out_projection(any))),
            function(holder(any))
        ));
        // A class argument is erased on every target: another instantiation of one class is one
        // representation, as the value class a library's channel segments wrap shows
        // (`SegmentOrClosed<Segment<*>>` and `SegmentOrClosed<ChannelSegment<E>>`).
        assert!(same_representation(holder(string), holder(any)));
        // An array keeps its element type as its runtime class, another classifier or another
        // nullability is another representation.
        let array = |element| Ty::obj_args("kotlin/Array", &[element]);
        assert!(!same_representation(array(string), array(any)));
        assert!(same_representation(array(string), array(string)));
        assert!(!same_representation(
            holder(any),
            Ty::obj_args("fixture/Other", &[any])
        ));
        assert!(!same_representation(holder(any), Ty::nullable(holder(any))));
        // A star-projected argument is one representation with any other argument.
        assert!(same_representation(
            holder(Ty::star_projection(Ty::nullable(any))),
            holder(Ty::out_projection(any))
        ));
    }

    #[test]
    fn projected_results_read_stars_only_in_authenticated_covariant_slots() {
        struct Classes(TypeVariance);
        impl TypeOracle for Classes {
            fn direct_supertypes(&self, _ty: Ty) -> Vec<Ty> {
                Vec::new()
            }
            fn type_param_variance(&self, _owner: TypeName, _index: usize) -> TypeVariance {
                self.0
            }
        }
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let formal = Ty::ty_param("declaration/T", any);
        let declared = Ty::obj_args("fixture/Result", &[formal]);
        let bindings = [(
            crate::types::TyParamName::from("declaration/T"),
            Ty::star_projection(any),
        )]
        .into_iter()
        .collect();
        let projected = declared.substitute_erased(&bindings);
        assert_eq!(
            projected,
            Ty::obj_args("fixture/Result", &[Ty::star_projection(any)])
        );
        let readable = Ty::obj_args("fixture/Result", &[any]);
        for (variance, expected) in [
            (TypeVariance::Out, true),
            (TypeVariance::In, false),
            (TypeVariance::Invariant, false),
        ] {
            let classes = Classes(variance);
            assert_eq!(same_type(Some(&classes), projected, readable), expected);
            assert_eq!(same_type(Some(&classes), readable, projected), expected);
            assert!(!same_type(
                Some(&classes),
                projected,
                Ty::obj_args("fixture/Result", &[Ty::String]),
            ));
        }
        assert!(!same_type(None, projected, readable));
        assert!(!same_type(
            Some(&Classes(TypeVariance::Out)),
            projected,
            any
        ));
        assert!(!same_type(
            Some(&Classes(TypeVariance::Out)),
            projected,
            Ty::obj_args("fixture/Other", &[any]),
        ));
    }

    #[test]
    fn a_star_nested_in_a_contravariant_slot_reads_at_its_lower_bound() {
        struct Classes;
        impl TypeOracle for Classes {
            fn direct_supertypes(&self, _ty: Ty) -> Vec<Ty> {
                Vec::new()
            }
            fn type_param_variance(&self, owner: TypeName, _index: usize) -> TypeVariance {
                if owner == TypeName::from("fixture/Sink") {
                    TypeVariance::In
                } else {
                    TypeVariance::Out
                }
            }
        }
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let star = Ty::star_projection(any);
        let sink = |argument| Ty::obj_args("fixture/Sink", &[argument]);
        let boxed = |argument| Ty::obj_args("fixture/Box", &[argument]);
        let written = sink(boxed(star));
        let lower = sink(boxed(Ty::Nothing));
        assert!(same_type(Some(&Classes), written, lower));
        assert!(same_type(Some(&Classes), lower, written));
        assert!(!same_type(Some(&Classes), written, sink(boxed(any))));
        // Two contravariant slots flip back: the star reads at its upper bound again.
        let doubly = sink(sink(boxed(star)));
        assert!(same_type(Some(&Classes), doubly, sink(sink(boxed(any)))));
        assert!(!same_type(
            Some(&Classes),
            doubly,
            sink(sink(boxed(Ty::Nothing)))
        ));
        // An explicit projection that restates the slot's variance is the same type in any
        // position, under a contravariant slot or not.
        let out_string = Ty::out_projection(Ty::String);
        assert!(same_type(
            Some(&Classes),
            sink(boxed(out_string)),
            sink(boxed(Ty::String))
        ));
        assert!(!same_type(Some(&Classes), sink(boxed(out_string)), lower));
        let in_string = Ty::in_projection(Ty::String);
        assert!(same_type(
            Some(&Classes),
            sink(sink(in_string)),
            sink(sink(Ty::String))
        ));
        // A covariant read keeps the star at its upper bound.
        assert!(same_type(Some(&Classes), boxed(star), boxed(any)));
        assert!(!same_type(None, written, lower));
    }

    #[test]
    fn a_contravariant_slots_star_reads_as_nothing() {
        struct Classes;
        impl TypeOracle for Classes {
            fn direct_supertypes(&self, _ty: Ty) -> Vec<Ty> {
                Vec::new()
            }
            fn type_param_variance(&self, _owner: TypeName, _index: usize) -> TypeVariance {
                TypeVariance::In
            }
        }
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let star = Ty::obj_args("fixture/Sink", &[Ty::star_projection(any)]);
        let nothing = Ty::obj_args("fixture/Sink", &[Ty::Nothing]);
        assert!(same_type(Some(&Classes), star, nothing));
        assert!(same_type(Some(&Classes), nothing, star));
        assert!(!same_type(
            Some(&Classes),
            star,
            Ty::obj_args("fixture/Sink", &[any]),
        ));
        assert!(!same_type(None, star, nothing));
    }

    #[test]
    fn an_invariant_slots_star_is_its_bound_read_as_out() {
        struct Classes;
        impl TypeOracle for Classes {
            fn direct_supertypes(&self, _ty: Ty) -> Vec<Ty> {
                Vec::new()
            }
            fn type_param_variance(&self, _owner: TypeName, _index: usize) -> TypeVariance {
                TypeVariance::Invariant
            }
        }
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let star = Ty::obj_args("fixture/Box", &[Ty::star_projection(any)]);
        let out = Ty::obj_args("fixture/Box", &[Ty::out_projection(any)]);
        assert!(same_type(Some(&Classes), star, out));
        assert!(same_type(Some(&Classes), out, star));
        assert!(!same_type(
            Some(&Classes),
            star,
            Ty::obj_args("fixture/Box", &[any]),
        ));
        assert!(!same_type(None, star, out));
    }

    #[test]
    fn ordinary_subtyping_consumes_the_explicit_applied_hierarchy() {
        struct Classes;
        impl TypeOracle for Classes {
            fn direct_supertypes(&self, ty: Ty) -> Vec<Ty> {
                if ty.kotlin_class_internal() == Some(crate::types::type_name("fixture/Child")) {
                    vec![Ty::obj_args("fixture/Parent", ty.type_args())]
                } else {
                    Vec::new()
                }
            }
        }
        let classes = Classes;
        let parameters = KlibTypeParameters::default();
        let child = Ty::obj_args("fixture/Child", &[Ty::String]);
        let parent = Ty::obj_args("fixture/Parent", &[Ty::String]);
        let unrelated = Ty::obj_args("fixture/Parent", &[Ty::Int]);
        assert!(ordinary_subtype(Some(&classes), &parameters, child, parent));
        assert!(!ordinary_subtype(
            Some(&classes),
            &parameters,
            child,
            unrelated
        ));
        assert!(!ordinary_subtype(None, &parameters, child, parent));
    }

    #[test]
    fn ordinary_subtyping_requires_evidence_and_preserves_all_formal_bounds() {
        let classes = NoClassEvidence;
        let mut parameters = KlibTypeParameters::default();
        let a = Ty::obj("fixture/A");
        let b = Ty::obj("fixture/B");
        let c = Ty::obj("fixture/C");
        let formal = Ty::ty_param("dependency/T", a);
        assert!(parameters.record_bounds(formal, vec![a, b]));
        for (sub, sup, expected) in [
            (formal, a, true),
            (formal, b, true),
            (formal, c, false),
            (Ty::String, formal, false),
        ] {
            assert_eq!(
                ordinary_subtype(Some(&classes), &parameters, sub, sup),
                expected
            );
            assert!(!ordinary_subtype(None, &parameters, sub, sup));
        }
        assert!(ordinary_subtype(None, &parameters, formal, formal));
    }

    #[test]
    fn ordinary_subtyping_preserves_array_projections_and_argument_arity() {
        let classes = NoClassEvidence;
        let parameters = KlibTypeParameters::default();
        let strings = Ty::obj_args("kotlin/Array", &[Ty::String]);
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        for (sup, expected) in [
            (Ty::obj_args("kotlin/Array", &[any]), false),
            (
                Ty::obj_args("kotlin/Array", &[Ty::out_projection(any)]),
                true,
            ),
            (Ty::obj_args("kotlin/Array", &[Ty::String, Ty::Int]), false),
        ] {
            assert_eq!(
                ordinary_subtype(Some(&classes), &parameters, strings, sup),
                expected
            );
            assert!(!ordinary_subtype(None, &parameters, strings, sup));
        }
    }
}
