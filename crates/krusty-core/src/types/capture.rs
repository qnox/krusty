//! Approximating captured types: the type a value publishes once a capture made while checking one
//! expression must not escape it.
//!
//! A capture ([`TyKind::Captured`]) exists only while the member access that introduced it is being
//! checked, so a call that consumes `holder.items` and `holder.sink` on a `Holder<*>` sees one type
//! for the star. A type that is stored (a declaration's inferred type, a published expression type)
//! cannot name it, so it is approximated by the use-site projection that reads the same values.

use super::{Ty, TyKind};

/// Which side of a value flow an occurrence is on, which decides the bound a capture approximates
/// to there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    /// The occurrence is read: a capture reads as its upper bound.
    Read,
    /// The occurrence is written: a capture admits only its lower bound.
    Write,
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
        approximate(self, Flow::Read)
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

fn approximate(ty: Ty, flow: Flow) -> Ty {
    if !ty.mentions_capture() {
        return ty;
    }
    match ty.kind() {
        TyKind::Captured(_, bounds) => match flow {
            Flow::Read => approximate(bounds.upper, flow),
            Flow::Write => approximate(bounds.lower, flow),
        },
        TyKind::Obj(classifier, arguments) => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .map(|&argument| match argument.kind() {
                    TyKind::Captured(_, bounds) => bounds.projection,
                    _ => approximate(argument, Flow::Read),
                })
                .collect::<Vec<_>>(),
        ),
        TyKind::Fun(signature) => Ty::fun_with_shape(
            signature
                .params
                .iter()
                .map(|&parameter| approximate(parameter, flow.flipped()))
                .collect(),
            approximate(signature.ret, flow),
            signature.context_count,
            signature.has_receiver,
            signature.suspend,
        ),
        TyKind::Nullable(inner) => Ty::nullable(approximate(inner, flow)),
        TyKind::PlatformNullable(inner) => Ty::platform_nullable(approximate(inner, flow)),
        TyKind::MutabilityFlexible(inner) => Ty::mutability_flexible(approximate(inner, flow)),
        TyKind::DefinitelyNotNull(inner) => approximate(inner, flow).definitely_non_null(),
        TyKind::InProjection(inner) => Ty::in_projection(approximate(inner, Flow::Write)),
        TyKind::OutProjection(inner) => Ty::out_projection(approximate(inner, Flow::Read)),
        TyKind::StarProjection(inner) => Ty::star_projection(approximate(inner, Flow::Read)),
        TyKind::RawProjection(inner) => Ty::raw_projection(approximate(inner, flow)),
        TyKind::Intersection(parts) => Ty::intersection(
            &parts
                .iter()
                .map(|&part| approximate(part, flow))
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
