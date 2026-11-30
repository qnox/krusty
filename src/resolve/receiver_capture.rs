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
use crate::types::{CaptureId, Ty, TyKind};

use super::scope::PathRoot;
use crate::ast::Expr;

use super::{Checker, CheckerScope, ExprId};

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

    /// A call argument's value is captured where it is evaluated: each occurrence of an argument
    /// expression (the same `w` twice in one call) has capture types of its own, so two of them
    /// are unrelated unless inference relates them. A value typed by a capture already, and one
    /// without a projected argument, keep their type.
    pub(super) fn capture_call_argument(&mut self, scope: &CheckerScope<'_>, argument: ExprId) {
        let ty = self.expr_types[argument.0 as usize];
        self.expr_types[argument.0 as usize] = self.capture_value(scope, argument, ty);
    }

    /// `ty`, the type one evaluation of the expression `value` has, with its projected arguments
    /// captured for that evaluation.
    pub(super) fn capture_value(&self, scope: &CheckerScope<'_>, value: ExprId, ty: Ty) -> Ty {
        // A call's result is the solution of a constraint system it shares with the call that
        // takes it as an argument; its open variables are solved there, so capturing the result
        // before that would close them. A value that still names a variable of a call being
        // solved is left to that system as well.
        // Inside a postponed lambda the argument may fix a variable of the call that owns the
        // lambda, and that variable's solution is approximated, never a capture.
        if ty.is_captured()
            || !self.postponed_call_constraints.is_empty()
            || matches!(
                self.file.expr(value),
                Expr::Call { .. } | Expr::SafeCall { .. }
            )
            || !Self::type_is_lexically_fixed(scope, ty)
        {
            return ty;
        }
        self.capture_projected_arguments(&CaptureSite::Expression(value), ty)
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
    (0..arguments.len())
        .map(|index| {
            classifier
                .type_param_bounds()
                .get(index)
                .and_then(|bounds| bounds.first())
                .map(|&bound| crate::types::ty_subst_keep_unbound_closed(bound, &bindings))
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")))
        })
        .collect()
}
