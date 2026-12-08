//! Approximating captured types: the type a value publishes once a capture made while checking one
//! expression must not escape it.
//!
//! A capture ([`TyKind::Captured`]) exists only while the member access that introduced it is being
//! checked, so a call that consumes `holder.items` and `holder.sink` on a `Holder<*>` sees one type
//! for the star. A type that is stored (a declaration's inferred type, a published expression type)
//! cannot name it, so it is approximated by the use-site projection that reads the same values.

use super::{CaptureId, Ty, TyKind, TypeName, TypeVariance};

/// Which side of a value flow an occurrence is on, which decides the bound a capture approximates
/// to there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// The occurrence is read: a capture reads as its upper bound.
    Read,
    /// The occurrence is written: a capture admits only its lower bound.
    Write,
}

type VarianceOracle<'a> = &'a dyn Fn(TypeName, usize) -> TypeVariance;

#[derive(Clone, Copy, Default)]
struct Variance<'a> {
    /// Declaration variance used to approximate an ordinary captured argument.
    result: Option<VarianceOracle<'a>>,
    /// Declaration variance used to keep a narrowed capture projected in a lower bound.
    lower_bound: Option<VarianceOracle<'a>>,
}

impl Variance<'_> {
    fn through_read(self, reads: bool) -> Self {
        Self {
            lower_bound: self.lower_bound.filter(|_| reads),
            ..self
        }
    }
}

/// Whether a projection of a capture is approximated with the capture inside it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Projected {
    Approximate,
    Keep,
    /// A type that declares the values it receives: what a projection or a function parameter
    /// admits is read, as the type of the declaration that introduces them.
    Declared,
}

impl Flow {
    fn flipped(self) -> Flow {
        match self {
            Flow::Read => Flow::Write,
            Flow::Write => Flow::Read,
        }
    }
}

impl Ty {
    /// This type with every capture replaced by what the position reads of it: a capture on its
    /// own (a value's type) reads as its upper bound, and as a classifier argument it becomes the
    /// use-site projection it was made from (`MutableList<Cap(*)>` is `MutableList<*>`). A capture
    /// a function type takes as a parameter is written, so it reads as its lower bound.
    pub fn approximate_captures(self) -> Ty {
        if !self.mentions_capture() {
            return self;
        }
        approximate(
            self,
            Flow::Read,
            Projected::Approximate,
            Variance::default(),
        )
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
        approximate(self, Flow::Read, Projected::Declared, Variance::default())
    }

    /// [`Self::approximate_captures`] for the result of a call that its consumer may still relate to
    /// the capture. An argument already projected over a capture (`Action<in Cap>`) is as narrow
    /// as the capture itself, so the result keeps it, and the consumer's own bound check decides.
    pub fn approximate_result_captures(self) -> Ty {
        if !self.mentions_capture() {
            return self;
        }
        approximate(self, Flow::Read, Projected::Keep, Variance::default())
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
        approximate(
            self,
            Flow::Read,
            Projected::Keep,
            Variance {
                result: Some(variance),
                ..Variance::default()
            },
        )
    }

    /// Approximate nested captures in a lower constraint without treating a narrowed capture
    /// as an exact invariant type argument. Only read-facing paths admit the widened projection.
    pub fn approximate_lower_bound_captures_with(self, variance: VarianceOracle<'_>) -> Ty {
        approximate(
            self,
            Flow::Read,
            Projected::Approximate,
            Variance {
                lower_bound: Some(variance),
                ..Variance::default()
            },
        )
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

fn non_null_read_capture_upper(argument: Ty) -> Option<Ty> {
    let TyKind::DefinitelyNotNull(inner) = argument.kind() else {
        return None;
    };
    let TyKind::Captured(_, bounds) = inner.kind() else {
        return None;
    };
    (bounds.lower == Ty::Nothing).then_some(bounds.upper)
}

fn approximate_lower_bound_argument(
    argument: Ty,
    flow: Flow,
    variance: Variance<'_>,
    formal_variance: impl FnOnce() -> TypeVariance,
) -> Ty {
    if !argument.mentions_capture() {
        return argument;
    }
    if flow == Flow::Write {
        return approximate(
            argument,
            Flow::Read,
            Projected::Approximate,
            variance.through_read(false),
        );
    }
    if let Some(upper) = non_null_read_capture_upper(argument) {
        // Narrowing the upper bound does not make the captured argument exact.
        let upper = || {
            approximate(upper, Flow::Read, Projected::Approximate, variance).definitely_non_null()
        };
        return match formal_variance() {
            TypeVariance::Invariant => Ty::out_projection(upper()),
            TypeVariance::Out => upper(),
            TypeVariance::In => Ty::Nothing,
        };
    }

    // Only a covariant parent lets a nested result projection widen the original type.
    let reads_result = matches!(argument.kind(), TyKind::OutProjection(_))
        || formal_variance() == TypeVariance::Out;
    approximate(
        argument,
        Flow::Read,
        Projected::Approximate,
        variance.through_read(reads_result),
    )
}

fn approximate(ty: Ty, flow: Flow, projected: Projected, variance: Variance<'_>) -> Ty {
    if !ty.mentions_capture() {
        return ty;
    }
    match ty.kind() {
        TyKind::Captured(_, bounds) => match flow {
            Flow::Read => approximate(bounds.upper, flow, projected, variance),
            Flow::Write => approximate(bounds.lower, flow, projected, variance),
        },
        TyKind::Obj(classifier, arguments) => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .enumerate()
                .map(|(index, &argument)| match argument.kind() {
                    TyKind::Captured(_, bounds)
                        if matches!(
                            bounds.projection.kind(),
                            TyKind::StarProjection(_) | TyKind::OutProjection(_)
                        ) && variance.result.is_some_and(|variance| {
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
                        ) && variance.result.is_some_and(|variance| {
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
                    _ if variance.lower_bound.is_some() => {
                        approximate_lower_bound_argument(argument, flow, variance, || {
                            variance
                                .lower_bound
                                .map_or(TypeVariance::Invariant, |variance| {
                                    variance(classifier, index)
                                })
                        })
                    }
                    _ => approximate(argument, Flow::Read, projected, variance),
                })
                .collect::<Vec<_>>(),
        ),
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
                    approximate(parameter, flow, projected, variance.through_read(false))
                })
                .collect(),
            approximate(signature.ret, flow, projected, variance),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        ),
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
            let flow = if projected == Projected::Declared {
                Flow::Read
            } else {
                Flow::Write
            };
            Ty::in_projection(approximate(
                inner,
                flow,
                projected,
                variance.through_read(false),
            ))
        }
        TyKind::OutProjection(inner) => {
            Ty::out_projection(approximate(inner, Flow::Read, projected, variance))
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
    fn a_non_null_capture_keeps_its_classifier_argument_variance() {
        let captured = captured_star(1).definitely_non_null();
        let wrapper = Ty::obj_args("sample/View", &[captured]);
        let any = Ty::obj("kotlin/Any");
        for (variance, argument) in [
            (TypeVariance::Invariant, Ty::out_projection(any)),
            (TypeVariance::Out, any),
            (TypeVariance::In, Ty::Nothing),
        ] {
            assert_eq!(
                wrapper.approximate_lower_bound_captures_with(&|_, _| variance),
                Ty::obj_args("sample/View", &[argument])
            );
        }
    }

    #[test]
    fn result_projection_does_not_extend_through_a_consumer_input() {
        let captured = captured_star(1).definitely_non_null();
        let wrapper = Ty::obj_args("sample/View", &[captured]);
        let function = Ty::fun_with_shape(vec![wrapper], Ty::Unit, 0, false, false);
        assert_eq!(
            function.approximate_lower_bound_captures_with(&|_, _| TypeVariance::Invariant),
            function.approximate_captures()
        );

        let parent_name = super::super::type_name("sample/Holder");
        let parent = Ty::obj_args_name(parent_name, &[wrapper]);
        for parent_variance in [TypeVariance::In, TypeVariance::Invariant] {
            assert_eq!(
                parent.approximate_lower_bound_captures_with(&|classifier, _| {
                    if classifier == parent_name {
                        parent_variance
                    } else {
                        TypeVariance::Invariant
                    }
                }),
                parent.approximate_captures()
            );
        }
        let covariant = parent.approximate_lower_bound_captures_with(&|classifier, _| {
            if classifier == parent_name {
                TypeVariance::Out
            } else {
                TypeVariance::Invariant
            }
        });
        assert_eq!(
            covariant,
            Ty::obj_args_name(
                parent_name,
                &[Ty::obj_args(
                    "sample/View",
                    &[Ty::out_projection(Ty::obj("kotlin/Any"))],
                )],
            )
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
}
