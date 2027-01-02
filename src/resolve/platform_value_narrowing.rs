//! Where a value Java did not check for `null` is committed to a type that rejects it.
//!
//! kotlinc inserts its implicit not-null cast in `Fir2IrImplicitCastInserter.insertSpecialCast`: a
//! value whose type is flexible (`T!`) or carries `EnhancedNullability` is guarded wherever the
//! declared expected type does not accept `null`. The recorded positions become
//! `Intrinsics.checkNotNullExpressionValue` on the JVM.

use super::qualifiers::{incdec_runtime_operands, QualifierInput};
use super::{Checker, CheckerScope, ExprLowering, IncDecSite, ResolvedPropertyAccess, TypeInfo};
use crate::ast::{Expr, ExprId, Stmt, StmtId};
use crate::libraries::PropertyInfo;
use crate::symbol_resolver::ResolvedMember;
use crate::types::{Ty, TyKind};

/// Where a PLATFORM value is committed to a declared non-null type, as far as the guard's SHAPE is
/// concerned. Measured against kotlinc 2.4.10: a declared type propagates into a conditional, so each
/// branch is checked where it produces its value; a value argument does not, so the merged value is
/// checked instead — which is why the two are distinguished rather than treated as one position set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformNarrowing {
    /// A property/local with an explicit type, a return, an assignment.
    Declaration,
    /// The arms of a `try` no declared type reaches: each is checked where it produces its value,
    /// without the name of its producer.
    UnnamedArms,
    /// A conditional no declared type reaches, committed to the type its own arms give it.
    Inferred,
    /// A value argument (including the parameter of a non-null-typed lambda), a default argument,
    /// or an extension call's explicit receiver.
    Argument,
}

/// Where a platform value is committed to a declared non-null type, and whether that type is a
/// supertype of the value's own non-null type. kotlinc narrows such a value to its own type and
/// leaves the widening to the consumer, which on the JVM writes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformNarrowingSite {
    pub position: PlatformNarrowing,
    pub widens_to_expected: bool,
    /// The value merges into `Any` when checked against `Any`: only a conditional led by a non-null
    /// arm that carries an enhanced Java arm checks its arms individually against `Any`, while a
    /// plain unannotated Java arm merges into `Any` and is checked once after the join.
    pub merges_into_any: bool,
}

/// The applied and declared types of one selected parameter.
pub(super) struct ParameterTypeExpectation {
    pub(super) expected: Ty,
    pub(super) declared: Ty,
    /// The declaration carries a non-null Java enhancement. It does not impose a Kotlin
    /// runtime assertion on a value passed directly to it.
    pub(super) enhanced: bool,
    /// The unapplied callback declaration before receiver substitution, used for rigid Java SAM
    /// lambda parameters.
    pub(super) callback_declaration: Option<Ty>,
}

impl ParameterTypeExpectation {
    pub(super) fn new(expected: Ty, declared: Ty) -> Self {
        Self {
            expected,
            declared,
            enhanced: false,
            callback_declaration: None,
        }
    }
}

/// The declaration's spelling of a subscript operator's value parameter, where it is one of the
/// operator's own type parameters: `map[key] = value` guards `key` and `value` against `set(K, V)`,
/// not against the types this call applied. `values` counts the value parameters, which follow any
/// context parameters in `signature`.
pub(super) fn declared_operator_parameter(
    signature: Option<&crate::libraries::GenericSig>,
    values: usize,
    parameter: usize,
) -> Option<Ty> {
    let signature = signature?;
    let first = signature.params.len().checked_sub(values)?;
    let declared = *signature.params.get(first + parameter)?;
    let name = declared.non_null().ty_param_name()?;
    signature
        .formals
        .iter()
        .any(|formal| formal.as_str() == name)
        .then_some(declared)
}

impl Checker<'_> {
    /// Record that `e`'s PLATFORM type is committed to a declared non-null `expected` here.
    ///
    /// A Java value arrives as `T!`, which is usable as both `T` and `T?`; a declared non-null type
    /// is where the source picks the non-null bound and every later consumer — Kotlin call sites that
    /// skip null handling, Java nullness checkers reading `@NotNull`, krusty's own smart casts — is
    /// entitled to rely on it. kotlinc guards exactly this transition (see
    /// [`super::TypeInfo::platform_narrowings`]), unboxing into a primitive included; positions that
    /// keep the flexibility (`T?`, another `T!`) are left alone. A value carrying
    /// `EnhancedNullability` (a Java result enhanced to not-null, or a value derived from one
    /// through a marked type argument) is typed `T`, but Java never checked it either, so it is
    /// guarded at the same positions.
    ///
    /// The expression's RECORDED type is read rather than a caller-supplied one: lowering consumes
    /// the same `expr_types` entry, so a caller that has already narrowed the type for a diagnostic
    /// cannot make the two disagree.
    pub(super) fn narrow_platform_value(
        &mut self,
        expected: Ty,
        e: ExprId,
        position: PlatformNarrowing,
    ) {
        // A parameter narrowed here rejects `null`, even where a Java value made its type flexible
        // (`<T : Any>` solved as `String!`).
        let expected = match position {
            PlatformNarrowing::Argument => expected.platform_lower_bound(),
            _ => expected,
        };
        if self.guard_platform_value(expected, e, position) {
            self.note_java_nullable_result(e, expected);
        }
    }

    /// Record the guard [`Self::narrow_platform_value`] asks for, without reporting the value: a
    /// receiver is reported as the receiver it is. Returns whether `expected` rejects `null`.
    pub(super) fn guard_platform_value(
        &mut self,
        expected: Ty,
        e: ExprId,
        position: PlatformNarrowing,
    ) -> bool {
        if !self.expr_types[e.0 as usize].is_platform_nullable() && !self.has_enhanced_result(e) {
            return false;
        }
        // A read of a compile-time constant is replaced by its value, which is never `null`, so
        // there is nothing to guard.
        if self.resolved_constants.contains_key(&e) || !expected_type_rejects_null(expected) {
            return false;
        }
        // A conditional the declared type does not reach is typed by its arms. One led by a non-null
        // arm is non-null, so each platform arm is checked where it produces its value; one led by a
        // platform arm is flexible and its value is checked once after the join.
        let non_null_led = self.conditional_led_by_platform(e) == Some(false);
        let position = match position {
            // An arm kotlinc enhanced is coerced where it is produced once the conditional is typed
            // by a non-null first arm, whichever consumer takes it; a plain Java value handed to
            // an argument is checked after the join.
            PlatformNarrowing::Argument if non_null_led && self.has_enhanced_result(e) => {
                self.arm_checks(e)
            }
            PlatformNarrowing::Inferred if non_null_led => self.arm_checks(e),
            PlatformNarrowing::Inferred => PlatformNarrowing::Argument,
            other => other,
        };
        let own = self.expr_types[e.0 as usize].non_null();
        let widens_to_expected = own.is_reference()
            && own != expected.non_null()
            && crate::symbol_resolver::resolution_subtype(
                &self.fed_source(),
                own,
                expected.non_null(),
            );
        self.platform_narrowings.insert(
            e,
            PlatformNarrowingSite {
                position,
                widens_to_expected,
                merges_into_any: !(non_null_led && self.has_enhanced_result(e)),
            },
        );
        true
    }

    /// A value argument of a parameter whose declaration rejects `null`. The call may bind a type
    /// parameter to a platform type (`T : Any` bound to `String!`), but the declaration still takes
    /// a checked value, so the check is against the non-null face of the bound parameter.
    pub(super) fn narrow_platform_argument(&mut self, expected: Ty, argument: ExprId) {
        self.narrow_platform_value(
            expected.platform_lower_bound(),
            argument,
            PlatformNarrowing::Argument,
        );
    }

    /// How the arms of the conditional `e` are checked when each is coerced where it is produced: a
    /// `try` leaves its arms unnamed.
    fn arm_checks(&self, e: ExprId) -> PlatformNarrowing {
        if matches!(self.file.expr(e), Expr::Try { .. }) {
            PlatformNarrowing::UnnamedArms
        } else {
            PlatformNarrowing::Declaration
        }
    }

    /// Whether the first arm of the `if`, `when`, `try` or elvis `e` is a Java value, `None` for any
    /// other node.
    fn conditional_led_by_platform(&self, e: ExprId) -> Option<bool> {
        let first = match self.file.expr(e) {
            Expr::If { then_branch, .. } => *then_branch,
            Expr::When { arms, .. } => arms.first()?.body,
            Expr::Elvis { lhs, .. } => *lhs,
            Expr::Try { body, .. } => *body,
            _ => return None,
        };
        Some(
            self.expr_types[first.0 as usize].is_platform_nullable()
                || self.has_enhanced_result(first),
        )
    }

    /// Whether `e`, reached through blocks, is an arm of the conditional being checked around it:
    /// the outermost conditional commits its arms, so a nested one is guarded in place by it.
    fn is_conditional_arm(&self, e: ExprId) -> bool {
        let mut child = e;
        for frame in self
            .conditional_flow
            .expectation_frames
            .iter()
            .rev()
            .skip(1)
        {
            let parent = frame.expression();
            return match self.file.expr(parent) {
                Expr::Block { trailing, .. } if *trailing == Some(child) => {
                    child = parent;
                    continue;
                }
                Expr::If {
                    then_branch,
                    else_branch,
                    ..
                } => child == *then_branch || *else_branch == Some(child),
                Expr::When { arms, .. } => arms.iter().any(|arm| arm.body == child),
                Expr::Try { body, catches, .. } => {
                    child == *body || catches.iter().any(|catch| catch.body == child)
                }
                Expr::Elvis { rhs, .. } => child == *rhs,
                _ => false,
            };
        }
        false
    }

    /// Whether `e` is the written receiver of the member access being checked around it.
    fn is_member_receiver(&self, e: ExprId) -> bool {
        self.conditional_flow
            .expectation_frames
            .iter()
            .rev()
            .nth(1)
            .is_some_and(|frame| {
                let member = match self.file.expr(frame.expression()) {
                    Expr::Call { callee, .. } => *callee,
                    _ => frame.expression(),
                };
                matches!(self.file.expr(member), Expr::Member { receiver, .. } if *receiver == e)
            })
    }

    /// A conditional no declared type reaches whose arms include a Java value.
    ///
    /// kotlinc types the conditional by its arms and coerces each arm to that type in fir2ir. One
    /// led by a non-null arm is non-null, so every Java arm is checked where it produces its value;
    /// one led by a Java arm stays flexible and its value is checked once after the join. A `try`
    /// checks its arms without a name, an elvis commits its right side, and a conditional handed to
    /// a consumer that accepts `null` keeps a flexible lead as it is. The declared type of an
    /// inferred function or property is then the non-null type (`is_committed_conditional`).
    pub(super) fn narrow_inferred_conditional(
        &mut self,
        e: ExprId,
        joined: Ty,
        expected: Option<Ty>,
    ) {
        if joined.is_nullable() && !joined.is_platform_nullable() {
            return;
        }
        let arms: Vec<ExprId> = match self.file.expr(e) {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => vec![*then_branch, *else_branch],
            Expr::When { arms, .. } => arms.iter().map(|arm| arm.body).collect(),
            Expr::Try { body, catches, .. } => std::iter::once(*body)
                .chain(catches.iter().map(|catch| catch.body))
                .collect(),
            Expr::Elvis { lhs, rhs } => vec![*lhs, *rhs],
            _ => return,
        };
        let platform = |checker: &Self, arm: ExprId| {
            checker.expr_types[arm.0 as usize].is_platform_nullable()
                || checker.has_enhanced_result(arm)
        };
        if !arms.iter().any(|&arm| platform(self, arm)) || self.is_conditional_arm(e) {
            return;
        }
        // A flexible conditional handed to a consumer that accepts `null` is not committed, and
        // neither is one passed as an argument: the parameter it is bound to decides whether its
        // value is checked after the join, once that parameter is selected.
        // The same holds for a receiver, whose callable's receiver type decides.
        if (expected.is_some_and(|ty| ty.is_nullable() || ty.is_platform_nullable())
            || self.unshaped_argument == Some(e)
            || self.is_member_receiver(e))
            && platform(self, arms[0])
        {
            return;
        }
        // An elvis whose left side is a Java value yields it as it is.
        if matches!(self.file.expr(e), Expr::Elvis { .. }) && platform(self, arms[0]) {
            return;
        }
        self.narrow_platform_value(joined, e, PlatformNarrowing::Inferred);
    }

    /// The value of a `return` in expression position (`x ?: return java()`) leaving the
    /// function: typed against the declared result, and a platform value is committed to it as a
    /// return statement commits one.
    pub(super) fn returned_function_value(
        &mut self,
        scope: &CheckerScope<'_>,
        value: ExprId,
    ) -> Ty {
        let returned = self.expr_expected(scope, value, self.ret_ty);
        self.narrow_platform_value(self.ret_ty, value, PlatformNarrowing::Declaration);
        returned
    }

    /// An extension call's explicit `receiver` is the argument of the extension's receiver
    /// parameter, and kotlinc's implicit not-null cast guards it like one: a Java value is checked
    /// where the DECLARED receiver (`Iterable<T>`) rejects `null`, against the receiver as the
    /// call `applied` it. A receiver declared as a type parameter is never checked, whatever its
    /// bound (`T : Comparable<T>`): the parameter is inferred from the receiver's own flexible
    /// type. A safe call has tested the receiver.
    pub(super) fn narrow_extension_receiver(
        &mut self,
        call: ExprId,
        receiver: ExprId,
        declared: Option<Ty>,
        applied: Ty,
    ) {
        let declared = declared.unwrap_or(applied);
        if !matches!(self.file.expr(call), Expr::SafeCall { .. })
            && !matches!(declared.kind(), TyKind::TyParam(..))
            && !declared.upper_bound_admits_null()
        {
            self.guard_platform_value(applied, receiver, PlatformNarrowing::Argument);
        }
    }

    /// Publish the selected extension property read `expression` after guarding its explicit
    /// receiver against the receiver parameter its getter declares.
    pub(super) fn record_guarded_extension_property_get(
        &mut self,
        expression: crate::ast::ExprId,
        access: Box<ResolvedPropertyAccess>,
    ) {
        if let Expr::Member { receiver, .. } = *self.file.expr(expression) {
            let getter = &access.property.getter;
            let declared = getter
                .generic_sig
                .as_ref()
                .and_then(|signature| signature.receiver);
            if let Some(applied) = access.property.receiver {
                self.narrow_extension_receiver(expression, receiver, declared, applied);
            }
        }
        self.record_extension_property_get(expression, access);
    }

    /// Guard the explicit receiver of the extension property write `stmt` against the receiver
    /// parameter the setter `declared`, as it is `applied`. A safe write has tested the receiver.
    pub(super) fn narrow_extension_write_receiver(
        &mut self,
        stmt: StmtId,
        declared: Option<Ty>,
        applied: Ty,
    ) {
        let Stmt::AssignMember {
            receiver,
            safe: false,
            ..
        } = *self.file.stmt(stmt)
        else {
            return;
        };
        self.narrow_extension_receiver(receiver, receiver, declared, applied);
    }

    /// [`Self::narrow_extension_write_receiver`] for a top-level extension property's setter.
    pub(super) fn narrow_extension_property_write_receiver(
        &mut self,
        stmt: StmtId,
        property: &PropertyInfo,
    ) {
        let (Some(setter), Some(applied)) = (property.setter.as_ref(), property.receiver) else {
            return;
        };
        let declared = setter
            .generic_sig
            .as_ref()
            .and_then(|signature| signature.receiver);
        self.narrow_extension_write_receiver(stmt, declared, applied);
    }

    /// A member extension's explicit receiver is the argument of its extension receiver
    /// parameter, guarded like an ordinary extension's against the receiver the member extension
    /// declares (its dispatch class's type arguments applied).
    pub(super) fn narrow_member_extension_receiver(
        &mut self,
        call: ExprId,
        selected: &super::MemberExtensionFunctionCandidate,
    ) {
        if let Some(receiver) = crate::ast::explicit_call_receiver(self.file, call) {
            let declared = Some(selected.priority.declared_receiver);
            self.narrow_extension_receiver(call, receiver, declared, selected.extension_receiver);
        }
    }

    /// An operator convention's explicit receiver (`map[k] = v`, `list += x`, `map + pair`) is the
    /// argument of the selected extension's receiver parameter, guarded like a written call's.
    pub(super) fn narrow_operator_receiver(
        &mut self,
        receiver: ExprId,
        call: &super::ResolvedCall,
    ) {
        let Some((declared, applied)) = call.extension_receiver_types() else {
            return;
        };
        // The receiver an operator convention records is the operand as written; a declared
        // receiver that rejects `null` commits a Java operand to its non-null face.
        self.narrow_extension_receiver(
            receiver,
            receiver,
            declared,
            applied.platform_lower_bound(),
        );
    }

    /// An enhanced Java result initializing a declaration whose type is inferred from it.
    ///
    /// kotlinc's expected type there is the declaration's own type, which is the initializer's
    /// type without its `EnhancedNullability` attribute, so the value is guarded on the way in
    /// (`val s = sb.toString()`). A flexible initializer gives the declaration a flexible type,
    /// which accepts `null`, and a conditional keeps the attribute on the declaration; both stay
    /// unguarded.
    pub(super) fn narrow_enhanced_value(&mut self, expected: Ty, value: ExprId) {
        if self.has_enhanced_call_result(value) {
            self.narrow_platform_value(expected, value, PlatformNarrowing::Declaration);
        }
    }

    /// Record the selected `get` operator of the subscript `index` over `receiver`. Its receiver
    /// is the call's receiver like a written call's, so the marks of its type arguments reach the
    /// element it produces.
    pub(super) fn record_indexed_get(
        &mut self,
        index: ExprId,
        receiver: ExprId,
        target: super::ResolvedCall,
    ) {
        self.record_flexible_call_inputs(index, Some(receiver), false);
        self.resolved_calls.insert(index, target);
    }

    /// Publishes which operands of the expanded `++`/`--` block `e` are evaluated once.
    pub(super) fn record_incdec_access_operands(&mut self, scope: &CheckerScope<'_>, e: ExprId) {
        if let Some(access) = self.file.incdec_accesses.get(&e) {
            let runtime_operands = incdec_runtime_operands(self.file, access, |operand| {
                self.qualifier(scope, QualifierInput::Expression(operand))
            });
            self.expr_lowers
                .insert(e, ExprLowering::IncDecAccessOperands(runtime_operands));
        }
    }

    /// The type of the checked block `e`. A postfix `++`/`--` over a platform value commits the
    /// value it keeps to the operator's receiver, so the increment's own result is not flexible.
    pub(super) fn finish_incdec_access(&mut self, e: ExprId, result: Ty) -> Ty {
        let Some(access) = self
            .file
            .incdec_accesses
            .get(&e)
            .filter(|access| !access.prefix)
        else {
            return result;
        };
        let (value, update) = (access.value, access.update);
        if let (Stmt::Local { init, .. }, Some(resolution)) = (
            self.file.stmt(value),
            self.resolved_inc_dec.get(&IncDecSite::Statement(update)),
        ) {
            let (init, receiver) = (*init, resolution.receiver_ty);
            // Only an enhanced result (`ArrayList<Int>.get`) is committed. A flexible one, as of
            // `Vector<Int>.get`, stays the platform value it is.
            if !self.has_enhanced_result(init) {
                return result;
            }
            self.narrow_platform_value(receiver, init, PlatformNarrowing::Declaration);
        }
        if result.is_platform_nullable() {
            result.platform_lower_bound()
        } else {
            result
        }
    }

    /// Whether `e` produces an enhanced result: a call whose value carries `EnhancedNullability`,
    /// or a value conditional or `try` one of whose branches produces one (a common
    /// supertype keeps the attribute). A declared type reaching the conditional then guards its
    /// branches where they produce their values.
    fn has_enhanced_result(&self, e: ExprId) -> bool {
        match self.file.expr(e) {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                return self.branch_has_enhanced_result(*then_branch)
                    || self.branch_has_enhanced_result(*else_branch);
            }
            Expr::When { arms, .. } => {
                return arms
                    .iter()
                    .any(|arm| self.branch_has_enhanced_result(arm.body));
            }
            // A `try` produces its value through its body or one of its catches.
            Expr::Try { body, catches, .. } => {
                return self.branch_has_enhanced_result(*body)
                    || catches
                        .iter()
                        .any(|clause| self.branch_has_enhanced_result(clause.body));
            }
            // An elvis produces its value through its left side when that is not null, and its
            // right side commits the Java value kotlinc checks.
            Expr::Elvis { rhs, .. } => return self.branch_has_enhanced_result(*rhs),
            // `when (val x = ...)` is a block declaring the subject before the `when`.
            Expr::Block { .. } => {
                let produced = super::conditional_branch::branch_value_expression(self.file, e);
                return produced != e && self.has_enhanced_result(produced);
            }
            _ => {}
        }
        self.has_enhanced_call_result(e)
    }

    /// A branch produces its value through its trailing expression, past any statements and
    /// nested blocks before it.
    fn branch_has_enhanced_result(&self, branch: ExprId) -> bool {
        self.has_enhanced_result(super::conditional_branch::branch_value_expression(
            self.file, branch,
        ))
    }

    fn has_enhanced_call_result(&self, e: ExprId) -> bool {
        self.value_enhancement(e).head()
    }

    /// The selected member's value parameters as the member DECLARES them for this receiver: the
    /// class's type arguments applied, the call's own type arguments not.
    ///
    /// kotlinc's implicit not-null cast reads an argument's expected type from the unsubstituted
    /// callee parameter, where a method type parameter with a nullable bound accepts `null`
    /// (`Box<String>().put(v, extra)` with `fun <R> put(value: T, extra: R)` guards `v` but not
    /// `extra`). `visible` is the parameter list after contextual reordering by `indices`; a
    /// non-generic member declares exactly those types.
    pub(super) fn declared_member_params(
        &self,
        selected: &ResolvedMember,
        indices: &[usize],
        visible: &[Ty],
    ) -> Vec<Ty> {
        let Some(signature) = selected
            .member
            .generic_sig
            .as_ref()
            .filter(|signature| signature.params.len() == selected.member.params.len())
        else {
            return visible.to_vec();
        };
        let bindings = self.member_receiver_type_bindings(selected.receiver, &selected.member);
        indices
            .iter()
            .zip(visible)
            .map(|(&parameter, &visible)| {
                signature
                    .params
                    .get(parameter)
                    .map_or(visible, |&declared| {
                        crate::symbol_resolver::ty_subst_keep_unbound(declared, &bindings)
                    })
            })
            .collect()
    }
}

impl super::ResolvedCall {
    /// The receiver an extension call declares, when its selection records one, and that receiver
    /// as the call applied it. `None` for a call that is not an extension.
    pub(super) fn extension_receiver_types(&self) -> Option<(Option<Ty>, Ty)> {
        match self {
            // A non-generic extension has no generic signature; its selected declaration still
            // records the receiver it declares.
            Self::Extension(extension) => Some((
                extension
                    .callable
                    .generic_sig
                    .as_ref()
                    .and_then(|signature| signature.receiver)
                    .or(extension.callable.source_receiver),
                extension.receiver,
            )),
            Self::MemberExtension {
                generic_sig,
                extension_receiver,
                ..
            } => Some((
                generic_sig
                    .as_ref()
                    .and_then(|signature| signature.receiver),
                *extension_receiver,
            )),
            _ => None,
        }
    }
}

impl super::ContextualCallShape {
    /// The source-visible parameters as the callee declares them, before the call's own type
    /// arguments apply: kotlinc reads an argument's implicit not-null cast from the unsubstituted
    /// parameter, so a value passed to `fun <T> T.to(that: T)` or `class Box<T>(value: T)` is not
    /// guarded. `declared` is the callee's parameter list in the layout this shape was built from;
    /// a list too short to hold them leaves the selected parameters as declared.
    pub(super) fn declared_params(&self, declared: &[Ty]) -> Vec<Ty> {
        if declared.len()
            < self
                .parameter_indices
                .iter()
                .max()
                .map_or(0, |&index| index + 1)
        {
            return self.params.clone();
        }
        self.parameter_indices
            .iter()
            .map(|&parameter| declared[parameter])
            .collect()
    }
}

/// Whether a value committed to the declared `expected` type must not be `null`: the negation of
/// kotlinc's `acceptsNullValues` in `Fir2IrImplicitCastInserter.insertSpecialCast`. A nullable or
/// flexible type accepts `null`, and so does a type parameter whose upper bound does. A value
/// coerced to `Unit` or committed to `Nothing`, a projection, and an erroneous or unsolved type
/// commit the value to no type that could reject it.
///
/// Ordinary calls and generated delegation forwarders both decide their implicit not-null cast
/// here, so the two cannot disagree on which declared types accept `null`.
pub(super) fn expected_type_rejects_null(expected: Ty) -> bool {
    let mut current = expected;
    let mut seen = crate::fx_hash::HashSet::default();
    loop {
        match current.kind() {
            TyKind::Unit
            | TyKind::Nothing
            | TyKind::Error
            | TyKind::Pending
            | TyKind::InProjection(_)
            | TyKind::OutProjection(_)
            | TyKind::StarProjection(_) => return false,
            TyKind::TyParam(name, bound) | TyKind::Var(name, bound) if seen.insert(name) => {
                current = bound
            }
            TyKind::TyParam(..) | TyKind::Var(..) => return false,
            // A value is written through a capture as its lower bound, which is what must accept
            // `null`; a capture without one commits the value to no type, as a projection does.
            TyKind::Captured(_, bounds) if bounds.lower != Ty::Nothing => current = bounds.lower,
            TyKind::Captured(..) => return false,
            _ => return !current.admits_null(),
        }
    }
}

impl TypeInfo {
    /// Whether `e` itself produces a value Java never checked: a flexible `T!` or a call result
    /// carrying `EnhancedNullability`.
    ///
    /// A conditional committed to a declared type is guarded branch by branch, and kotlinc's
    /// implicit cast lands only where a branch's own value is such a value: a sibling branch that
    /// produces a Kotlin `String` stays unchecked.
    pub(crate) fn produces_unchecked_java_value(&self, e: ExprId) -> bool {
        self.expr_types[e.0 as usize].is_platform_nullable() || self.enhanced_values.contains(&e)
    }
}
