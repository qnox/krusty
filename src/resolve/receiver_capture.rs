//! Capture conversion of a member access's receiver.
//!
//! A member of `Holder<T>` selected through a `Holder<*>` value has the types of `Holder<Cap>`,
//! where `Cap` is the captured type of the star: `items: MutableList<T>` reads as
//! `MutableList<Cap>`, so two members of one receiver mention the same unknown type, and a call such
//! as `bind(holder.type, holder.sink)` can solve its type variable to it. kotlinc captures the
//! receiver once per stable value: the same local variable, parameter or `this` captured twice is
//! one capture, while any other receiver expression (`h!!`, a call, a property of another value)
//! captures anew each time it is evaluated, so two reads of it are unrelated types.

use std::cell::{OnceCell, RefCell};

use crate::fx_hash::{HashMap, HashSet};
use crate::types::{CaptureId, Ty, TyKind, TypeName};

pub(in crate::resolve) mod projection_capture;

use super::scope::PathRoot;
use crate::ast::{Expr, File};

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
pub(super) struct ReceiverCaptures(RefCell<Made>, OnceCell<HashSet<ExprId>>);

#[derive(Default)]
struct Made {
    next: u32,
    declarations: HashMap<u32, super::lexical_bindings::LexicalValueDeclaration>,
    ids: HashMap<(CaptureSite, TypeName, usize, Ty), CaptureId>,
    /// The argument calls whose results kept their captures.
    kept_results: HashSet<ExprId>,
}

impl ReceiverCaptures {
    /// Whether `expression` is written as a value argument of a call.
    fn is_call_argument(&self, file: &File, expression: ExprId) -> bool {
        self.1
            .get_or_init(|| {
                file.expr_arena
                    .iter()
                    .filter_map(|node| match node {
                        Expr::Call { args, .. }
                        | Expr::SafeCall {
                            args: Some(args), ..
                        } => Some(args),
                        _ => None,
                    })
                    .flatten()
                    .copied()
                    .collect()
            })
            .contains(&expression)
    }

    /// Keep the capture of `call`'s result when it is written as an argument, and say whether
    /// it was.
    pub(super) fn keep_as_argument(&self, file: &File, call: ExprId) -> bool {
        let argument = self.is_call_argument(file, call);
        if argument {
            self.0.borrow_mut().kept_results.insert(call);
        }
        argument
    }

    /// Whether an argument of `call` kept its captured result.
    pub(super) fn kept_an_argument(&self, file: &File, call: ExprId) -> bool {
        let (Expr::Call { args, .. }
        | Expr::SafeCall {
            args: Some(args), ..
        }) = file.expr(call)
        else {
            return false;
        };
        let made = self.0.borrow();
        args.iter()
            .any(|argument| made.kept_results.contains(argument))
    }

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

    fn id(
        &self,
        site: &CaptureSite,
        classifier: TypeName,
        argument: usize,
        projection: Ty,
    ) -> CaptureId {
        let mut made = self.0.borrow_mut();
        let key = (site.clone(), classifier, argument, projection);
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

    /// Whether a value of `root` proven `earlier` is a `proof` already. Its projected arguments
    /// are captured first, as for any subtype check of a value: a contravariant classifier's
    /// `Sink<*>` is no `Sink<E>`.
    pub(super) fn proof_covers(&self, root: PathRoot, earlier: Ty, proof: Ty) -> bool {
        let earlier = self.capture_projected_arguments(&CaptureSite::Stable(root), earlier);
        crate::assignable::is_assignable(&crate::assignable::TyCtx::new(), self, earlier, proof)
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
                && self.postponed_context_sensitive_name(arg).is_none()
            {
                let _ = self.check_call_argument_or_postpone_context_sensitive_name(scope, arg);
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
        projection_capture::capture_projected_arguments(
            ty,
            &|owner| self.resolved_type_name(owner),
            &|owner, index| crate::assignable::TypeOracle::type_param_variance(self, owner, index),
            &|owner, index, projection| self.receiver_captures.id(site, owner, index, projection),
            &|sub, sup| {
                crate::assignable::is_subtype(&crate::assignable::TyCtx::new(), self, sub, sup)
            },
        )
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
