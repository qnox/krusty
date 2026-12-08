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
use crate::ast::Expr;

use super::{Checker, CheckerScope, ExprId};

/// What one capture is the capture of: the value a stable access path names, or one evaluation
/// of a receiver expression that has no stable path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum CaptureSite {
    Stable(PathRoot),
    /// A lexical value by its written declaration, which every re-check of the body that declares
    /// it shares, unlike the flow identity each check allocates anew.
    Declared(super::lexical_bindings::LexicalValueDeclaration),
    Expression(ExprId),
}

/// The captures made while checking one file, so a re-check of the same receiver finds the capture
/// the first check made.
#[derive(Default)]
pub(super) struct ReceiverCaptures(RefCell<Made>);

#[derive(Default)]
struct Made {
    next: u32,
    declarations: HashMap<u32, super::lexical_bindings::LexicalValueDeclaration>,
    ids: HashMap<(CaptureSite, usize, Ty), CaptureId>,
}

impl ReceiverCaptures {
    /// Record the declaration the lexical value with flow identity `flow` was written by.
    pub(super) fn note_declaration(
        &self,
        flow: u32,
        declaration: super::lexical_bindings::LexicalValueDeclaration,
    ) {
        self.0.borrow_mut().declarations.insert(flow, declaration);
    }

    fn declaration(&self, flow: u32) -> Option<super::lexical_bindings::LexicalValueDeclaration> {
        self.0.borrow().declarations.get(&flow).copied()
    }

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

/// A selected parameter: the type the argument is checked against, and whether inference
/// instantiated it from the callee's own type variables.
#[derive(Clone, Copy)]
pub(super) struct InferredParameter {
    pub(super) expected: Ty,
    pub(super) inferred: bool,
}

impl Checker<'_> {
    /// `receiver`'s type `ty` with each projected argument of its classifier captured. A type
    /// without a projected argument is returned unchanged.
    pub(super) fn capture_receiver(&self, receiver: ExprId, ty: Ty) -> Ty {
        let site = match self.expr_access_path(receiver) {
            Some(path)
                if path.segments.is_empty() && !matches!(path.root, PathRoot::TopLevel(_)) =>
            {
                match path.root {
                    PathRoot::Value(flow) => self
                        .receiver_captures
                        .declaration(flow)
                        .map_or(CaptureSite::Stable(path.root), CaptureSite::Declared),
                    root => CaptureSite::Stable(root),
                }
            }
            _ => CaptureSite::Expression(receiver),
        };
        self.capture_projected_arguments(&site, ty)
    }

    /// Capture every implicit receiver's projected arguments; see [`Self::capture_implicit_receiver`].
    pub(super) fn capture_implicit_receivers(&self, receivers: &mut [super::ImplicitReceiver]) {
        for receiver in receivers {
            receiver.ty = self.capture_implicit_receiver(receiver.identity, receiver.ty);
        }
    }

    /// A lambda or callable reference is written through a capture as its lower bound
    /// (`Container<in Element>.add({})` converts the lambda to an `Element`).
    pub(super) fn written_through_capture(&self, argument: ExprId, expected: Ty) -> Ty {
        match (self.file.expr(argument), expected.non_null().kind()) {
            (Expr::Lambda { .. } | Expr::CallableRef { .. }, TyKind::Captured(_, bounds))
                if bounds.lower != Ty::Nothing =>
            {
                expected.rewrap_nullability(bounds.lower)
            }
            _ => expected,
        }
    }

    /// An implicit receiver's type with its projected arguments captured: the receiver is one
    /// stable value, so every member selected through it shares one capture.
    pub(super) fn capture_implicit_receiver(&self, identity: (usize, usize), ty: Ty) -> Ty {
        self.capture_projected_arguments(&CaptureSite::Stable(PathRoot::Receiver(identity)), ty)
    }

    /// Ensure each non-contextual argument has been type-checked so the lowerer sees real types,
    /// then capture its value. Lambdas and callable references are postponed: both require the
    /// selected function/SAM shape, and checking either eagerly can publish diagnostics for an
    /// interpretation that overload selection never chooses. Checked arguments are skipped to
    /// avoid duplicate work.
    pub(super) fn check_eager_call_arguments(&mut self, scope: &CheckerScope<'_>, args: &[ExprId]) {
        for &arg in args {
            if !self.file.is_callable_syntax(arg)
                && self.expr_types[arg.0 as usize] == Ty::Error
                && self.postponed_context_sensitive_name(scope, arg).is_none()
            {
                self.expr(scope, arg);
            }
            self.capture_call_argument(scope, arg);
        }
    }

    /// A call argument's value is captured where it is evaluated: each occurrence of an argument
    /// expression (the same `w` twice in one call) has capture types of its own, so two of them
    /// are unrelated unless inference relates them. A value typed by a capture already, and one
    /// without a projected argument, keep their type.
    fn capture_call_argument(&mut self, scope: &CheckerScope<'_>, argument: ExprId) {
        let ty = self.expr_types[argument.0 as usize];
        self.expr_types[argument.0 as usize] = self.capture_value(scope, argument, ty);
    }

    /// The type of `value` an argument check reads against its selected parameter. A parameter
    /// inference instantiated was solved from evidence in which a capture nested in the argument is
    /// read through the projection it was made from (`DerivedPublisher<Cap(out T)>` supplies
    /// `BasePublisher<Document<out T>>`). Where the solution kept a capture instead (`drain(values,
    /// sink)` solves its variable to the receiver's capture), the argument keeps it too. A
    /// parameter declared without call variables compares the capture itself.
    pub(super) fn captured_call_argument(
        &self,
        scope: &CheckerScope<'_>,
        value: ExprId,
        ty: Ty,
        parameter: InferredParameter,
    ) -> Ty {
        let captured = self.capture_value(scope, value, ty);
        if parameter.inferred
            && !parameter.expected.mentions_capture()
            && captured.mentions_capture()
            && !captured.non_null().is_captured()
        {
            captured.approximate_captures()
        } else {
            captured
        }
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
            // A wrapper around a value nothing was captured in stays as written: re-wrapping would
            // drop how the type spells (an enhanced `Int!` is not a plain platform `Int`).
            TyKind::Nullable(inner)
            | TyKind::PlatformNullable(inner)
            | TyKind::MutabilityFlexible(inner)
                if self.capture_projected_arguments(site, inner) == inner =>
            {
                ty
            }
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
                let mut captured = arguments.to_vec();
                // A formal whose bound names another projected formal reads that formal's own
                // capture (`B : Data<C>` on `<*, *>` bounds the capture of `B` by `Data<Cap C>`),
                // so build the captures a bound mentions first. A formal that names itself, or
                // formals that name each other, read the projection instead: a capture cannot be
                // named inside its own bound.
                let mut pending = (0..arguments.len())
                    .filter(|&index| is_use_site(arguments[index]))
                    .collect::<Vec<_>>();
                while !pending.is_empty() {
                    let names = pending
                        .iter()
                        .map(|&index| classifier.type_params()[index].to_string())
                        .collect::<Vec<_>>();
                    let ready = pending
                        .iter()
                        .copied()
                        .filter(|&index| {
                            !classifier
                                .type_param_bounds()
                                .get(index)
                                .and_then(|bounds| bounds.first())
                                .is_some_and(|bound| {
                                    bound.mentions_open_ty_param(&|name| {
                                        !pending.iter().zip(&names).any(|(&other, spelled)| {
                                            other != index && spelled == name
                                        })
                                    })
                                })
                        })
                        .collect::<Vec<_>>();
                    let ready = if ready.is_empty() {
                        pending.clone()
                    } else {
                        ready
                    };
                    let bounds = ready
                        .iter()
                        .map(|&index| {
                            formal_bound(&classifier, arguments.as_slice(), &captured, index)
                        })
                        .collect::<Vec<_>>();
                    for (&index, bound) in ready.iter().zip(bounds) {
                        let argument = arguments[index];
                        // A projection that says what the formal's declared variance already
                        // says is no projection: `*` stays a star (an extension lookup still
                        // sees the projection) that reads as the formal's bound, `out X` on an
                        // `out` formal reads as `X`, and `in X` on an `in` formal as `X`. Nothing
                        // is unknown that a capture would have to stand for.
                        let declared =
                            crate::assignable::TypeOracle::type_param_variance(self, owner, index);
                        captured[index] = match (argument.kind(), declared) {
                            (TyKind::StarProjection(_), TypeVariance::Out) => {
                                Ty::star_projection(bound)
                            }
                            (TyKind::OutProjection(inner), TypeVariance::Out)
                            | (TyKind::InProjection(inner), TypeVariance::In) => inner,
                            _ => {
                                let id = self.receiver_captures.id(site, index, argument);
                                // A bound that names its own formal (`T : A<T>`) names the
                                // capture inside itself. The capture is not a finite tree, so it
                                // unrolls once: inside its bound it stands as a capture bounded by
                                // the projection read, which approximates back to `A<*>`.
                                captured[index] = Ty::captured(id, argument, bound);
                                let unrolled = formal_bound(
                                    &classifier,
                                    arguments.as_slice(),
                                    &captured,
                                    index,
                                );
                                Ty::captured(id, argument, unrolled)
                            }
                        };
                    }
                    pending.retain(|index| !ready.contains(index));
                }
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

/// The declared upper bound of `classifier`'s formal `index`, read through the arguments the
/// application writes (`class Box<A, B : List<A>>` applied to `<String, *>` bounds `B` by
/// `List<String>`). A projected formal already captured in `captured` reads as that capture; one
/// not yet captured reads as its projection.
fn formal_bound(classifier: &LibraryType, arguments: &[Ty], captured: &[Ty], index: usize) -> Ty {
    let mut bindings = super::source_type_resolution::projected_classifier_argument_bindings(
        classifier.type_params(),
        &arguments.iter().copied().map(Some).collect::<Vec<_>>(),
    );
    for (position, (formal, &argument)) in
        classifier.type_params().iter().zip(arguments).enumerate()
    {
        if !is_use_site(argument) {
            continue;
        }
        let read = if captured[position] != argument {
            captured[position]
        } else if let TyKind::StarProjection(_) = argument.kind() {
            Ty::star_projection(Ty::nullable(Ty::obj("kotlin/Any")))
        } else {
            argument
        };
        bindings.insert(crate::types::TyParamName::new(formal), read);
    }
    let bounds = classifier
        .type_param_bounds()
        .get(index)
        .map(|bounds| {
            bounds
                .iter()
                .map(|&bound| crate::types::ty_subst_keep_unbound_closed(bound, &bindings))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    match bounds.as_slice() {
        [] => Ty::nullable(Ty::obj("kotlin/Any")),
        [only] => *only,
        _ => Ty::intersection(&bounds),
    }
}

/// Whether a parameter accepts `null`. An argument is written through a capture as its lower
/// bound, which decides it.
pub(super) fn parameter_admits_null(declared: Ty) -> bool {
    match declared.kind() {
        TyKind::Captured(_, bounds) if bounds.lower != Ty::Nothing => {
            bounds.lower.upper_bound_admits_null()
        }
        _ => declared.upper_bound_admits_null(),
    }
}
