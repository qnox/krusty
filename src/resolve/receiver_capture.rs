//! Capture conversion of a member access's receiver.
//!
//! A member of `Holder<T>` selected through a `Holder<*>` value has the types of `Holder<Cap>`,
//! where `Cap` is the captured type of the star: `items: MutableList<T>` reads as
//! `MutableList<Cap>`, so two members of one receiver mention the same unknown type, and a call such
//! as `bind(holder.type, holder.sink)` can solve its type variable to it. kotlinc captures the
//! receiver once per stable value: the same local variable, parameter or `this` captured twice is
//! one capture, while any other receiver expression (`h!!`, a call, a property of another value)
//! captures anew each time it is evaluated, so two reads of it are unrelated types.

use std::cell::RefCell;

use crate::fx_hash::HashMap;
use crate::libraries::LibraryType;
use crate::types::{CaptureId, Ty, TyKind, TypeVariance};

use super::scope::PathRoot;
use super::{Checker, ExprId};

/// What one capture is the capture of: the value a stable access path names, or one evaluation
/// of a receiver expression that has no stable path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum CaptureSite {
    Stable(PathRoot),
    Expression(ExprId),
}

/// The captures made while checking one file, so a re-check of the same receiver finds the capture
/// the first check made.
#[derive(Default)]
pub(super) struct ReceiverCaptures(RefCell<Made>);

#[derive(Default)]
struct Made {
    next: u32,
    ids: HashMap<(CaptureSite, usize, Ty), CaptureId>,
}

impl ReceiverCaptures {
    fn id(&self, site: &CaptureSite, argument: usize, projection: Ty) -> CaptureId {
        let mut made = self.0.borrow_mut();
        let key = (site.clone(), argument, projection);
        if let Some(&id) = made.ids.get(&key) {
            return id;
        }
        made.next += 1;
        let id = CaptureId(made.next);
        made.ids.insert(key, id);
        id
    }
}

impl Checker<'_> {
    /// `receiver`'s type `ty` with each projected argument of its classifier captured. A type
    /// without a projected argument is returned unchanged.
    pub(super) fn capture_receiver(&self, receiver: ExprId, ty: Ty) -> Ty {
        let site = match self.expr_access_path(receiver) {
            Some(path)
                if path.segments.is_empty() && !matches!(path.root, PathRoot::TopLevel(_)) =>
            {
                CaptureSite::Stable(path.root)
            }
            _ => CaptureSite::Expression(receiver),
        };
        self.capture_projected_arguments(&site, ty)
    }

    /// An implicit receiver's type with its projected arguments captured: the receiver is one
    /// stable value, so every member selected through it shares one capture.
    pub(super) fn capture_implicit_receiver(&self, identity: (usize, usize), ty: Ty) -> Ty {
        self.capture_projected_arguments(&CaptureSite::Stable(PathRoot::Receiver(identity)), ty)
    }

    fn capture_projected_arguments(&self, site: &CaptureSite, ty: Ty) -> Ty {
        match ty.kind() {
            // A value typed by a capture selects its members through the bound the capture reads.
            TyKind::Captured(_, bounds) => bounds.upper,
            TyKind::Nullable(inner) => Ty::nullable(self.capture_projected_arguments(site, inner)),
            TyKind::PlatformNullable(inner) => {
                Ty::platform_nullable(self.capture_projected_arguments(site, inner))
            }
            TyKind::MutabilityFlexible(inner) => {
                Ty::mutability_flexible(self.capture_projected_arguments(site, inner))
            }
            TyKind::Obj(owner, arguments)
                if arguments.iter().any(|argument| is_use_site(*argument)) =>
            {
                let Some(classifier) = self.resolved_type_name(owner) else {
                    return ty;
                };
                let formals = formal_bounds(&classifier, arguments.as_slice());
                let captured = arguments
                    .iter()
                    .enumerate()
                    .map(|(index, &argument)| {
                        if !is_use_site(argument) {
                            return argument;
                        }
                        // A projection that says what the formal's declared variance already
                        // says is no projection: `*` and `out X` on an `out` formal read as the
                        // formal's bound and `X`, and `in X` on an `in` formal as `X`. Nothing is
                        // unknown that a capture would have to stand for.
                        let declared =
                            crate::assignable::TypeOracle::type_param_variance(self, owner, index);
                        match (argument.kind(), declared) {
                            (TyKind::StarProjection(_), TypeVariance::Out) => {
                                return formals[index];
                            }
                            (TyKind::OutProjection(inner), TypeVariance::Out)
                            | (TyKind::InProjection(inner), TypeVariance::In) => {
                                return inner;
                            }
                            _ => {}
                        }
                        let id = self.receiver_captures.id(site, index, argument);
                        Ty::captured(id, argument, formals[index])
                    })
                    .collect::<Vec<_>>();
                Ty::obj_args_name(owner, &captured)
            }
            _ => ty,
        }
    }
}

/// Whether `argument` is a use-site projection that a capture replaces.
fn is_use_site(argument: Ty) -> bool {
    matches!(
        argument.kind(),
        TyKind::InProjection(_) | TyKind::OutProjection(_) | TyKind::StarProjection(_)
    )
}

/// The declared upper bound of each of `classifier`'s formals, read through the arguments the
/// application writes (`class Box<A, B : List<A>>` applied to `<String, *>` bounds `B` by
/// `List<String>`).
fn formal_bounds(classifier: &LibraryType, arguments: &[Ty]) -> Vec<Ty> {
    let mut bindings = super::source_type_resolution::projected_classifier_argument_bindings(
        classifier.type_params(),
        &arguments.iter().copied().map(Some).collect::<Vec<_>>(),
    );
    // A bound that mentions a formal the application projects (`S : Entity<S>` applied to `*`)
    // reads that formal as its projection: the capture it bounds cannot be named inside itself.
    for (formal, &argument) in classifier.type_params().iter().zip(arguments) {
        if is_use_site(argument) {
            let read = match argument.kind() {
                TyKind::StarProjection(_) => {
                    Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))
                }
                _ => argument,
            };
            bindings.insert(crate::types::TyParamName::new(formal), read);
        }
    }
    let bound_of = |index: usize, bindings: &crate::types::TyParamBindings| {
        classifier
            .type_param_bounds()
            .get(index)
            .and_then(|bounds| bounds.first())
            .map(|&bound| crate::types::ty_subst_keep_unbound_closed(bound, bindings))
            .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")))
    };
    (0..arguments.len())
        .map(|index| bound_of(index, &bindings))
        .collect()
}
