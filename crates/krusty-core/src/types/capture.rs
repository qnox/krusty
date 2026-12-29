//! Approximating captured types: the type a value publishes once a capture made while checking one
//! expression must not escape it.
//!
//! A capture ([`TyKind::Captured`]) exists only while the member access that introduced it is being
//! checked, so a call that consumes `holder.items` and `holder.sink` on a `Holder<*>` sees one type
//! for the star. A type that is stored (a declaration's inferred type, a published expression type)
//! cannot name it, so it is approximated by the use-site projection that reads the same values.

use super::{CaptureId, CaptureOrigin, Ty, TyKind, TypeName, TypeVariance};

/// Which side of a value flow an occurrence is on, which decides the bound a capture approximates
/// to there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// The occurrence is read: a capture reads as its upper bound.
    Read,
    /// The occurrence is written: a capture admits only its lower bound.
    Write,
}

/// The declared variance of a classifier parameter when the approximation has its class model.
type Variance<'a> = Option<&'a dyn Fn(TypeName, usize) -> TypeVariance>;

fn declared_variance(variance: Variance<'_>, owner: TypeName, index: usize) -> TypeVariance {
    variance.map_or(TypeVariance::Invariant, |read| read(owner, index))
}

/// Whether a projection of a capture is approximated with the capture inside it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Projected {
    Approximate,
    Published,
    Keep,
    /// A type that declares the values it receives: what a projection or a function parameter
    /// admits is read, as the type of the declaration that introduces them.
    Declared,
    /// The type kotlinc's IR serializer writes for a call result: a capture a position produces
    /// reads as its upper bound and one it consumes as `Nothing`; see
    /// [`Ty::approximate_serialized_call_captures`].
    Serialized,
}

impl Flow {
    fn flipped(self) -> Flow {
        match self {
            Flow::Read => Flow::Write,
            Flow::Write => Flow::Read,
        }
    }
}

/// The upper bound of a capture of `out upper` on a formal declared with `formal_bound`: kotlinc
/// intersects the projection with the formal's declared bounds, so a value of the capture is also
/// a member of each of them (`out W` on `T : X, T : Z` reads as `W & X & Z`). A declaration
/// publishes the projection itself (`W`), which the intersection records as its approximation. An
/// undeclared bound adds nothing.
fn out_upper_of(upper: Ty, formal_bound: Ty) -> Ty {
    let trivial = Ty::obj("kotlin/Any");
    if formal_bound == Ty::nullable(trivial) || formal_bound.mentions_capture() {
        return upper;
    }
    let bounds = match formal_bound.kind() {
        TyKind::Intersection(parts) => parts.as_slice().to_vec(),
        _ => vec![formal_bound],
    };
    // A Java bound `B!` constrains a capture as `B`.
    let bounds = bounds.into_iter().map(|bound| match bound.kind() {
        TyKind::PlatformNullable(lower) => lower,
        _ => bound,
    });
    // `Any` (a declared `T : Any`, or a Java parameter's `Any!`) is a supertype of every
    // non-null projection and adds nothing to it. A projection that admits null loses it.
    let parts = std::iter::once(upper)
        .chain(bounds.filter(|bound| !(bound.non_null() == trivial && excludes_null(upper))))
        .collect::<Vec<_>>();
    if let [only] = parts.as_slice() {
        return *only;
    }
    Ty::intersection_approximated_to(&parts, Some(upper))
}

/// Whether no value of `ty` is null, read from the type alone: a type parameter admits null when
/// its bound does.
fn excludes_null(ty: Ty) -> bool {
    match ty.kind() {
        TyKind::Nullable(_) | TyKind::Null => false,
        TyKind::TyParam(_, bound) | TyKind::Var(_, bound) => excludes_null(bound),
        _ => true,
    }
}

impl Ty {
    pub(super) fn out_upper(upper: Ty, formal_bound: Ty) -> Ty {
        out_upper_of(upper, formal_bound)
    }

    /// This type with every capture replaced by what the position reads of it: a capture on its
    /// own (a value's type) reads as its upper bound, and as a classifier argument it becomes the
    /// use-site projection it was made from (`MutableList<Cap(*)>` is `MutableList<*>`). A capture
    /// a function type takes as a parameter is written, so it reads as its lower bound.
    pub fn approximate_captures(self) -> Ty {
        if !self.mentions_capture() {
            return self;
        }
        approximate(self, Flow::Read, Projected::Approximate, None)
    }

    /// Whether a capture sits below a classifier argument (`Box<Owner<Cap>>`). Projecting it
    /// there gives `Box<Owner<*>>`, which is not a supertype of the captured type: only an argument
    /// that is itself the capture can be read back as its projection.
    pub fn mentions_nested_capture(self) -> bool {
        matches!(self.non_null().kind(), TyKind::Obj(_, arguments)
        if arguments.iter().any(|argument| {
            argument.mentions_capture() && !argument.non_null().is_captured()
        }))
    }

    /// The type of a lambda expression with its own parameters read: a lambda declares its
    /// parameters, so a capture among them (a function type's parameter, or a SAM type's argument
    /// that `in` projects) is read as its upper bound (`{ it.foo() }` for an `Action<in Cap>` has
    /// an `it` of the bound's type), unlike a function value, which a consumer calls with a value
    /// the capture admits.
    pub fn approximate_lambda_captures(self) -> Ty {
        if !self.mentions_capture() {
            return self;
        }
        approximate(self, Flow::Read, Projected::Declared, None)
    }

    /// [`Self::approximate_captures`] for the result of a call that its consumer may still relate to
    /// the capture. An argument already projected over a capture (`Action<in Cap>`) is as narrow
    /// as the capture itself, so the result keeps it, and the consumer's own bound check decides.
    pub fn approximate_result_captures(self) -> Ty {
        if !self.mentions_capture() {
            return self;
        }
        approximate(self, Flow::Read, Projected::Keep, None)
    }

    /// [`Self::approximate_result_captures`] where a capture standing for a covariant formal's
    /// argument (`Pair<Cap, R>` of `Pair<out A, out B>`) reads as its upper bound, the type
    /// argument a call's own solution gives that formal, instead of the projection it came from.
    pub fn approximate_result_captures_with(
        self,
        variance: &dyn Fn(TypeName, usize) -> TypeVariance,
    ) -> Ty {
        if !self.mentions_capture() {
            return self;
        }
        approximate(self, Flow::Read, Projected::Keep, Some(variance))
    }

    /// The type kotlinc's IR writes for a call's result when the call's receiver applies captures
    /// (`PhaseContent<*, *>.sharedInterceptors()`), which a serialized library records and which
    /// differs from the type a source expression publishes ([`Self::approximate_published_captures`]):
    /// a capture the result produces reads as its upper bound and one it consumes as `Nothing`; an
    /// invariant argument that names one is an `out` projection of that approximation; a consumed
    /// capture that is itself an argument of a contravariant slot, or a produced function
    /// parameter, reads as the star of its bound; and a consumed application with an invariant
    /// argument that names a capture is `Nothing`, which no application of the class is a subtype
    /// of. `None` for a shape this does not decide.
    pub fn approximate_serialized_call_captures(
        self,
        variance: &dyn Fn(TypeName, usize) -> TypeVariance,
    ) -> Option<Ty> {
        Some(approximate(
            self,
            Flow::Read,
            Projected::Serialized,
            Some(variance),
        ))
    }

    /// Approximate a selected result for publication through its declared classifier slots.
    pub fn approximate_published_captures(
        self,
        variance: &dyn Fn(TypeName, usize) -> TypeVariance,
    ) -> Ty {
        approximate(self, Flow::Read, Projected::Published, Some(variance))
    }

    /// What a value must be to fit `self`: a capture with a lower bound (`Cap(in X)`) admits
    /// exactly the values that fit that bound, so it reads as the bound; any other type is itself.
    pub fn written_face(self) -> Ty {
        let (inner, nullable) = match self.kind() {
            TyKind::Nullable(inner) => (inner, true),
            _ => (self, false),
        };
        match inner.kind() {
            TyKind::Captured(_, bounds) if bounds.lower != Ty::Nothing => {
                if nullable {
                    Ty::nullable(bounds.lower)
                } else {
                    bounds.lower
                }
            }
            _ => self,
        }
    }

    /// Whether a type argument anywhere in this type is a use-site projection.
    pub fn mentions_projection(self) -> bool {
        match self.kind() {
            TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_) => true,
            TyKind::Obj(_, arguments) => arguments
                .iter()
                .any(|argument| argument.mentions_projection()),
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner) => inner.mentions_projection(),
            _ => false,
        }
    }

    /// Whether the capture `id` occurs anywhere in this type.
    pub fn mentions_capture_id(self, id: CaptureId) -> bool {
        match self.kind() {
            TyKind::Captured(found, _) => found == id,
            TyKind::Obj(_, arguments) => arguments
                .iter()
                .any(|argument| argument.mentions_capture_id(id)),
            TyKind::Fun(signature) => {
                signature
                    .params
                    .iter()
                    .any(|parameter| parameter.mentions_capture_id(id))
                    || signature.ret.mentions_capture_id(id)
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.mentions_capture_id(id),
            TyKind::Intersection(parts) => parts.iter().any(|part| part.mentions_capture_id(id)),
            TyKind::Unit
            | TyKind::Null
            | TyKind::Nothing
            | TyKind::Error
            | TyKind::Pending
            | TyKind::TyParam(..)
            | TyKind::Var(..) => false,
        }
    }

    /// The captures this type mentions with the projection each stands for, in order of first
    /// appearance and without repeating an identity.
    pub fn captures_in_order(self, found: &mut Vec<(CaptureId, Ty)>) {
        match self.kind() {
            TyKind::Captured(id, bounds) => {
                if !found.iter().any(|(known, _)| *known == id) {
                    found.push((id, bounds.projection));
                }
            }
            TyKind::Obj(_, arguments) => {
                for argument in arguments.iter() {
                    argument.captures_in_order(found);
                }
            }
            TyKind::Fun(signature) => {
                for parameter in signature.params.iter() {
                    parameter.captures_in_order(found);
                }
                signature.ret.captures_in_order(found);
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.captures_in_order(found),
            TyKind::Intersection(parts) => {
                for part in parts.iter() {
                    part.captures_in_order(found);
                }
            }
            TyKind::Unit
            | TyKind::Null
            | TyKind::Nothing
            | TyKind::Error
            | TyKind::Pending
            | TyKind::TyParam(..)
            | TyKind::Var(..) => {}
        }
    }

    /// Whether a capture occurs anywhere in this type.
    pub fn mentions_capture(self) -> bool {
        match self.kind() {
            TyKind::Captured(..) => true,
            TyKind::Obj(_, arguments) => {
                arguments.iter().any(|argument| argument.mentions_capture())
            }
            TyKind::Fun(signature) => {
                signature
                    .params
                    .iter()
                    .any(|parameter| parameter.mentions_capture())
                    || signature.ret.mentions_capture()
            }
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
            | TyKind::DefinitelyNotNull(inner)
            | TyKind::InProjection(inner)
            | TyKind::OutProjection(inner)
            | TyKind::StarProjection(inner)
            | TyKind::RawProjection(inner) => inner.mentions_capture(),
            TyKind::Intersection(parts) => parts.iter().any(|part| part.mentions_capture()),
            TyKind::Unit
            | TyKind::Null
            | TyKind::Nothing
            | TyKind::Error
            | TyKind::Pending
            | TyKind::TyParam(..)
            | TyKind::Var(..) => false,
        }
    }
}

fn published_capture_argument(
    ty: Ty,
    classifier: TypeName,
    index: usize,
    variance: Variance<'_>,
) -> Option<Ty> {
    let (inner, non_null) = match ty.kind() {
        TyKind::DefinitelyNotNull(inner) => (inner, true),
        _ => (ty, false),
    };
    let TyKind::Captured(_, bounds) = inner.kind() else {
        return None;
    };
    let declared = || declared_variance(variance, classifier, index);
    let upper = || {
        let bound = if non_null {
            bounds.upper.definitely_non_null()
        } else {
            bounds.upper
        };
        approximate(bound, Flow::Read, Projected::Published, variance)
    };
    if non_null {
        let lower = || {
            approximate(
                bounds.lower.definitely_non_null(),
                Flow::Write,
                Projected::Published,
                variance,
            )
        };
        match (bounds.projection.kind(), declared()) {
            (TyKind::OutProjection(_) | TyKind::InProjection(_), TypeVariance::Out) => {
                return Some(upper());
            }
            (TyKind::OutProjection(_) | TyKind::InProjection(_), TypeVariance::In) => {
                return Some(lower());
            }
            (TyKind::OutProjection(_), TypeVariance::Invariant) => {
                return Some(Ty::out_projection(upper()));
            }
            (TyKind::InProjection(_), TypeVariance::Invariant) => {
                return Some(Ty::in_projection(lower()));
            }
            _ => {}
        }
    }
    // A covariant slot reads what a capture of `in X` holds as the bound the capture is read
    // through: `Holder<in String>.items` is `List<Any?>`.
    if matches!(bounds.projection.kind(), TyKind::InProjection(_))
        && declared() == TypeVariance::Out
    {
        return Some(upper());
    }
    // An invariant slot holds what a capture of `out X` is read through as that same projection.
    if matches!(bounds.projection.kind(), TyKind::OutProjection(_))
        && declared() == TypeVariance::Invariant
    {
        return Some(Ty::out_projection(upper()));
    }
    let source = bounds
        .origin
        .filter(|_| bounds.projection.is_star_projection())?;
    match declared() {
        TypeVariance::Out => Some(upper()),
        TypeVariance::In => Some(bounds.lower),
        TypeVariance::Invariant if matches!(source, CaptureOrigin { classifier: owner, argument } if owner == classifier && argument as usize == index) => {
            if bounds.upper.mentions_capture() || bounds.upper.mentions_projection() {
                Some(bounds.projection)
            } else {
                Some(Ty::star_projection(bounds.upper))
            }
        }
        TypeVariance::Invariant => Some(Ty::out_projection(upper())),
    }
}

fn published_argument(
    ty: Ty,
    classifier: TypeName,
    index: usize,
    variance: Variance<'_>,
) -> Option<Ty> {
    if let Some(argument) = published_capture_argument(ty, classifier, index, variance) {
        return Some(argument);
    }
    if !matches!(ty.non_null().kind(), TyKind::Obj(..)) || !ty.mentions_capture() {
        return None;
    }
    let declared = declared_variance(variance, classifier, index);
    let upper = || approximate(ty, Flow::Read, Projected::Published, variance);
    Some(match declared {
        TypeVariance::Out => upper(),
        TypeVariance::In if ty.is_nullable() => Ty::nullable(Ty::Nothing),
        TypeVariance::In => Ty::Nothing,
        TypeVariance::Invariant => Ty::out_projection(upper()),
    })
}

/// The arguments of an application in the serialized configuration. A consumed application with
/// an invariant argument that names a capture is `Nothing`, which no application of the class is a
/// subtype of; a produced invariant one is an `out` projection of its approximation; a consumed
/// capture that is itself an argument of a contravariant slot reads as the star of its bound.
fn serialized_application(
    classifier: TypeName,
    arguments: &[Ty],
    flow: Flow,
    variance: Variance<'_>,
) -> Ty {
    let declared = |index| variance.map_or(TypeVariance::Invariant, |of| of(classifier, index));
    if flow == Flow::Write
        && arguments.iter().enumerate().any(|(index, argument)| {
            declared(index) == TypeVariance::Invariant && argument.mentions_capture()
        })
    {
        return Ty::Nothing;
    }
    let approximated = arguments
        .iter()
        .enumerate()
        .map(|(index, &argument)| match (declared(index), flow) {
            _ if !argument.mentions_capture() => argument,
            (TypeVariance::Out, _) => approximate(argument, flow, Projected::Serialized, variance),
            (TypeVariance::In, Flow::Read) if argument.is_captured() => star_of_bound(argument),
            (TypeVariance::In, _) => {
                approximate(argument, flow.flipped(), Projected::Serialized, variance)
            }
            (TypeVariance::Invariant, _) => Ty::out_projection(approximate(
                argument,
                Flow::Read,
                Projected::Serialized,
                variance,
            )),
        })
        .collect::<Vec<_>>();
    Ty::obj_args_name(classifier, &approximated)
}

fn star_of_bound(capture: Ty) -> Ty {
    match capture.kind() {
        TyKind::Captured(_, bounds) => Ty::star_projection(Ty::nullable(bounds.upper)),
        _ => capture,
    }
}

fn approximate(ty: Ty, flow: Flow, projected: Projected, variance: Variance<'_>) -> Ty {
    if !ty.mentions_capture() {
        return ty;
    }
    match ty.kind() {
        TyKind::Captured(_, bounds) => match flow {
            Flow::Read => approximate(bounds.upper, flow, projected, variance),
            Flow::Write if projected == Projected::Serialized => Ty::Nothing,
            Flow::Write => approximate(bounds.lower, flow, projected, variance),
        },
        TyKind::Obj(classifier, arguments) if projected == Projected::Serialized => {
            serialized_application(classifier, &arguments, flow, variance)
        }
        TyKind::Obj(classifier, arguments) => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .enumerate()
                .map(|(index, &argument)| {
                    if projected == Projected::Published && flow == Flow::Read {
                        if let Some(argument) =
                            published_argument(argument, classifier, index, variance)
                        {
                            return argument;
                        }
                    }
                    match argument.kind() {
                        TyKind::Captured(_, bounds)
                            if matches!(
                                bounds.projection.kind(),
                                TyKind::StarProjection(_) | TyKind::OutProjection(_)
                            ) && variance.is_some_and(|variance| {
                                variance(classifier, index) == TypeVariance::Out
                            }) =>
                        {
                            approximate(bounds.upper, Flow::Read, projected, variance)
                        }
                        // A contravariant formal takes what a capture of its projection admits, which
                        // nothing does for `out` and `*`: `In<Cap(out T)>` is `In<Nothing>`.
                        TyKind::Captured(_, bounds)
                            if matches!(
                                bounds.projection.kind(),
                                TyKind::StarProjection(_) | TyKind::OutProjection(_)
                            ) && variance.is_some_and(|variance| {
                                variance(classifier, index) == TypeVariance::In
                            }) =>
                        {
                            approximate(bounds.lower, Flow::Write, projected, variance)
                        }
                        // The bare star a capture stands for reads as the bound its formal declares
                        // when that bound is a plain type. A bound that is itself projected (a
                        // recursive formal's `Entity<*>`) is what the star stands for without naming.
                        TyKind::Captured(_, bounds)
                            if matches!(bounds.projection.kind(), TyKind::StarProjection(_))
                                && !bounds.upper.mentions_capture()
                                && !bounds.upper.mentions_projection() =>
                        {
                            Ty::star_projection(bounds.upper)
                        }
                        TyKind::Captured(_, bounds) => bounds.projection,
                        _ => approximate(
                            argument,
                            if projected == Projected::Published {
                                flow
                            } else {
                                Flow::Read
                            },
                            projected,
                            variance,
                        ),
                    }
                })
                .collect::<Vec<_>>(),
        ),
        TyKind::Fun(signature) if projected == Projected::Serialized => Ty::fun_annotated(
            signature
                .params
                .iter()
                .map(|&parameter| match (parameter.is_captured(), flow) {
                    (true, Flow::Read) => star_of_bound(parameter),
                    _ => approximate(parameter, flow.flipped(), projected, variance),
                })
                .collect::<Vec<_>>(),
            approximate(signature.ret, flow, projected, variance),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
            signature.annotations.clone(),
        )
        .with_function_kind(signature.kind),
        TyKind::Fun(signature) => Ty::fun_with_shape(
            signature
                .params
                .iter()
                .map(|&parameter| {
                    let flow = if projected == Projected::Declared {
                        flow
                    } else {
                        flow.flipped()
                    };
                    approximate(parameter, flow, projected, variance)
                })
                .collect(),
            approximate(signature.ret, flow, projected, variance),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        )
        .with_function_kind(signature.kind),
        TyKind::Nullable(inner) => Ty::nullable(approximate(inner, flow, projected, variance)),
        TyKind::PlatformNullable(inner) => {
            Ty::platform_nullable(approximate(inner, flow, projected, variance))
        }
        TyKind::MutabilityFlexible(inner) => {
            Ty::mutability_flexible(approximate(inner, flow, projected, variance))
        }
        TyKind::DefinitelyNotNull(inner) => {
            approximate(inner, flow, projected, variance).definitely_non_null()
        }
        TyKind::InProjection(inner) | TyKind::OutProjection(inner)
            if projected == Projected::Keep && inner.is_captured() =>
        {
            ty
        }
        TyKind::InProjection(inner) => {
            let flow = match projected {
                Projected::Declared => Flow::Read,
                Projected::Published => flow.flipped(),
                _ => Flow::Write,
            };
            Ty::in_projection(approximate(inner, flow, projected, variance))
        }
        TyKind::OutProjection(inner) => {
            let flow = if projected == Projected::Published {
                flow
            } else {
                Flow::Read
            };
            Ty::out_projection(approximate(inner, flow, projected, variance))
        }
        TyKind::StarProjection(inner) => {
            Ty::star_projection(approximate(inner, Flow::Read, projected, variance))
        }
        TyKind::RawProjection(inner) => {
            Ty::raw_projection(approximate(inner, flow, projected, variance))
        }
        TyKind::Intersection(parts) => Ty::intersection(
            &parts
                .iter()
                .map(|&part| approximate(part, flow, projected, variance))
                .collect::<Vec<_>>(),
        ),
        TyKind::Unit
        | TyKind::Null
        | TyKind::Nothing
        | TyKind::Error
        | TyKind::Pending
        | TyKind::TyParam(..)
        | TyKind::Var(..) => ty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::CaptureId;

    fn any_nullable() -> Ty {
        Ty::nullable(Ty::obj("kotlin/Any"))
    }

    fn star() -> Ty {
        Ty::star_projection(any_nullable())
    }

    fn captured_star(id: u32) -> Ty {
        Ty::captured(CaptureId(id), star(), any_nullable())
    }

    #[test]
    fn a_capture_is_identified_by_its_id() {
        assert_eq!(captured_star(1), captured_star(1));
        assert_ne!(captured_star(1), captured_star(2));
    }

    #[test]
    fn a_star_capture_reads_as_its_upper_bound_and_admits_nothing() {
        let TyKind::Captured(_, bounds) = captured_star(1).kind() else {
            panic!("a star projection is captured");
        };
        assert_eq!(bounds.upper, any_nullable());
        assert_eq!(bounds.lower, Ty::Nothing);
        assert_eq!(captured_star(1).approximate_captures(), any_nullable());
    }

    #[test]
    fn an_in_capture_reads_the_formal_bound_and_admits_its_projection() {
        let string = Ty::obj("kotlin/String");
        let capture = Ty::captured(CaptureId(3), Ty::in_projection(string), any_nullable());
        let TyKind::Captured(_, bounds) = capture.kind() else {
            panic!("an in projection is captured");
        };
        assert_eq!((bounds.upper, bounds.lower), (any_nullable(), string));
    }

    #[test]
    fn a_capture_as_a_classifier_argument_approximates_to_its_projection() {
        let list = Ty::obj_args("kotlin/collections/MutableList", &[captured_star(1)]);
        assert_eq!(
            list.approximate_captures(),
            Ty::obj_args("kotlin/collections/MutableList", &[star()])
        );
        assert!(list.mentions_capture());
        assert!(!list.approximate_captures().mentions_capture());
    }

    #[test]
    fn a_star_capture_keeps_its_original_slot_and_projects_its_bound_elsewhere() {
        let owner = Ty::obj("test/Pair").obj_internal().expect("classifier");
        let bound = Ty::obj("kotlin/CharSequence");
        let capture = Ty::captured_argument(
            CaptureId(1),
            star(),
            bound,
            super::super::CaptureOrigin {
                classifier: owner,
                argument: 0,
            },
        );
        let both = Ty::obj_args_name(owner, &[capture, capture]);
        assert_eq!(
            both.approximate_published_captures(&|_, _| TypeVariance::Invariant),
            Ty::obj_args_name(
                owner,
                &[Ty::star_projection(bound), Ty::out_projection(bound)]
            ),
        );
        assert_eq!(
            Ty::obj_args("test/Wrapped", &[capture])
                .approximate_published_captures(&|_, _| TypeVariance::Invariant),
            Ty::obj_args("test/Wrapped", &[Ty::out_projection(bound)]),
        );
        let explicit = Ty::obj_args("test/Wrapped", &[star()]);
        assert_eq!(explicit.approximate_captures(), explicit);
    }

    #[test]
    fn published_nested_captures_follow_the_outer_formal_variance() {
        let classifier = |name| Ty::obj(name).obj_internal().expect("classifier");
        let captured = Ty::captured_argument(
            CaptureId(1),
            star(),
            any_nullable(),
            CaptureOrigin {
                classifier: classifier("test/Owner"),
                argument: 0,
            },
        )
        .definitely_non_null();
        let wrapper = classifier("test/Wrapper");
        let reader = classifier("test/ReadOnly");
        let consumer = classifier("test/Consumer");
        let member = Ty::obj_args_name(wrapper, &[captured]);
        let approximated = Ty::obj_args_name(wrapper, &[Ty::out_projection(Ty::obj("kotlin/Any"))]);
        let variance = |owner, _| {
            if owner == reader {
                TypeVariance::Out
            } else if owner == consumer {
                TypeVariance::In
            } else {
                TypeVariance::Invariant
            }
        };
        assert_eq!(
            Ty::obj_args_name(wrapper, &[member]).approximate_published_captures(&variance),
            Ty::obj_args_name(wrapper, &[Ty::out_projection(approximated)]),
        );
        assert_eq!(
            Ty::obj_args_name(reader, &[member]).approximate_published_captures(&variance),
            Ty::obj_args_name(reader, &[approximated]),
        );
        assert_eq!(
            Ty::obj_args_name(consumer, &[member]).approximate_published_captures(&variance),
            Ty::obj_args_name(consumer, &[Ty::Nothing]),
        );
        assert_eq!(
            Ty::obj_args_name(consumer, &[Ty::nullable(member)])
                .approximate_published_captures(&variance),
            Ty::obj_args_name(consumer, &[Ty::nullable(Ty::Nothing)]),
        );
    }

    #[test]
    fn a_function_parameter_writes_its_capture() {
        let consumer = Ty::fun_with_shape(vec![captured_star(1)], Ty::Unit, 0, false, false);
        assert_eq!(
            consumer.approximate_captures(),
            Ty::fun_with_shape(vec![Ty::Nothing], Ty::Unit, 0, false, false)
        );
        let producer = Ty::fun_with_shape(vec![], captured_star(1), 0, false, false);
        assert_eq!(
            producer.approximate_captures(),
            Ty::fun_with_shape(vec![], any_nullable(), 0, false, false)
        );
    }

    #[test]
    fn nullability_is_kept_around_an_approximated_capture() {
        assert_eq!(
            Ty::nullable(captured_star(1)).approximate_captures(),
            any_nullable()
        );
    }
    #[test]
    fn an_out_capture_is_also_each_declared_bound_of_its_formal() {
        let (w, x, z) = (Ty::obj("W"), Ty::obj("X"), Ty::obj("Z"));
        let formal = Ty::intersection(&[x, z]);
        let capture = Ty::captured(CaptureId(1), Ty::out_projection(w), formal);
        let upper = capture.contributed_to_out_projection();
        assert_eq!(upper, Ty::intersection_approximated_to(&[w, x, z], Some(w)));
        assert_eq!(capture.approximate_captures(), upper);
    }

    #[test]
    fn an_out_capture_of_a_nullable_projection_on_a_non_null_formal_excludes_null() {
        let projected = Ty::nullable(Ty::obj("W"));
        let capture = Ty::captured(
            CaptureId(1),
            Ty::out_projection(projected),
            Ty::obj("kotlin/Any"),
        );
        let upper = capture.contributed_to_out_projection();
        assert_eq!(
            upper,
            Ty::intersection_approximated_to(&[projected, Ty::obj("kotlin/Any")], Some(projected))
        );
    }

    #[test]
    fn an_undeclared_or_trivial_formal_bound_adds_nothing_to_an_out_capture() {
        let throwable = Ty::obj("kotlin/Throwable");
        for formal in [any_nullable(), Ty::obj("kotlin/Any")] {
            let capture = Ty::captured(CaptureId(1), Ty::out_projection(throwable), formal);
            assert_eq!(capture.contributed_to_out_projection(), throwable);
        }
    }
    #[test]
    fn a_serialized_call_result_reads_produced_captures_as_bounds_and_consumed_ones_as_nothing() {
        let owner = Ty::obj("test/Context").obj_internal().expect("classifier");
        let bound = Ty::obj("kotlin/Any");
        let capture = |index| {
            Ty::captured_argument(
                CaptureId(index),
                star(),
                bound,
                CaptureOrigin {
                    classifier: owner,
                    argument: index,
                },
            )
        };
        let invariant = |_, _| TypeVariance::Invariant;
        // A list of callbacks consuming the receiver and the value: `MutableList<out
        // suspend Nothing.(*) -> Unit>`, not the star application the published form keeps.
        let applied = Ty::fun_with_shape(
            vec![
                Ty::obj_args_name(owner, &[capture(0), capture(1)]),
                capture(1),
            ],
            Ty::Unit,
            0,
            true,
            true,
        );
        let list = Ty::obj_args("kotlin/collections/MutableList", &[applied]);
        let serialized = list
            .approximate_serialized_call_captures(&invariant)
            .expect("the shape is decided");
        let expected_callback = Ty::fun_with_shape(
            vec![Ty::Nothing, Ty::star_projection(Ty::nullable(bound))],
            Ty::Unit,
            0,
            true,
            true,
        );
        assert_eq!(
            serialized,
            Ty::obj_args(
                "kotlin/collections/MutableList",
                &[Ty::out_projection(expected_callback)]
            )
        );
        assert!(!serialized.mentions_capture());
        // A produced capture is its bound; an invariant argument that names one is `out`.
        assert_eq!(
            Ty::obj_args("kotlin/collections/MutableList", &[capture(0)])
                .approximate_serialized_call_captures(&invariant),
            Some(Ty::obj_args(
                "kotlin/collections/MutableList",
                &[Ty::out_projection(bound)]
            )),
        );
    }
}
