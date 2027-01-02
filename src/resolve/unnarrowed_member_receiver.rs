//! The dispatch receiver of a member selected through a smart-cast receiver.
//!
//! A smart cast adds the narrowed type's member scope to the receiver's own. When the member it
//! selects is the very declaration the receiver's declared type already exposes, with the same
//! signature, kotlinc keeps that member of the declared type and its unnarrowed receiver: no cast
//! is needed to call it. `x: A; if (x is B) x.f()` calls `A.f` on `x` when `B` only inherits `f`;
//! a real override in the narrowed class (`D.f`) still needs the cast. So does a member of a generic
//! classifier: the narrowed class inherits it through a substitution of that classifier's type
//! parameters, which is a different member from the one the declared type exposes, even when the
//! substituted signature is unchanged (`x: Base<String>; if (x is Leaf) x.plain()` calls
//! `Leaf.plain`). And so does a protected member that only the narrowed receiver may access from
//! the calling class (`a: A; if (a is B) a.f()` inside `B`).
//!
//! A call argument follows the same rule: kotlinc casts a smart-cast stable value only where the
//! parameter needs it. `x: Int?; if (x != null) y.equals(x)` passes `x` itself to `equals(Any?)`,
//! with no unboxing and reboxing; `f(x)` for `f(Int)` still unboxes the narrowed value.

use super::scope::{NarrowPath, PathRoot};
use super::stable_path::StablePathRead;
use super::{Checker, CheckerScope, ExprId, MemberCallTowerRung, Ty};
use crate::fir::ResolvedDelegatedMember;
use crate::fx_hash::HashMap;
use crate::symbol_source::SymbolSource;
use crate::types::{TyKind, TypeName};

/// What the checker recorded about reads kept at their declared type instead of the smart-cast one.
#[derive(Default)]
pub(super) struct UnnarrowedReads {
    /// The declared type a read, call or access keeps as its dispatch receiver or argument.
    pub(super) dispatch_calls: HashMap<ExprId, Ty>,
    /// The type a conditional's branches have when each is read narrowed, for a conditional whose
    /// branches are read at their declared type: what a variable it is assigned to is smart cast to.
    conditional_flow_types: HashMap<ExprId, Ty>,
    /// The narrowed type of a branch read at its declared type.
    branch_flow_types: HashMap<ExprId, Ty>,
}

/// A local initialized with a smart-cast value that has several types.
pub(super) struct SmartCastAlias {
    /// The type the value already has, which the new local is declared with.
    pub(super) declared: Ty,
    /// The types proved for the value beside it.
    proofs: Vec<Ty>,
}

impl Checker<'_> {
    /// `val q = k` where a smart cast made `k` a `K & A`: kotlinc types `q` the same way, so it
    /// is declared `K`, takes `k` as it is, and starts with `k`'s proofs.
    pub(super) fn aliased_smart_cast(
        &mut self,
        scope: &CheckerScope<'_>,
        (is_var, annotation): (bool, Option<Ty>),
        init: ExprId,
        actual: Ty,
    ) -> Option<SmartCastAlias> {
        if is_var || annotation.is_some() {
            return None;
        }
        let path = self.unnarrowed_read_path(init, false)?;
        let mut proofs = self.lookup_intersection_narrowing(scope, &path);
        let declared = StablePathRead::new(self)
            .declared_ty(scope, &path)?
            .definitely_non_null();
        // Two proofs are two types whether or not one of them is the declared one.
        if proofs.len() < 2 {
            return None;
        }
        proofs.retain(|&proof| proof != declared);
        // The value may be declared nullable: the proofs that add to it also prove it non-null.
        self.record_unnarrowed_read(init, (declared != actual).then_some(declared));
        Some(SmartCastAlias { declared, proofs })
    }

    /// Gives the new `val` `name` what its initializer proves beyond the declared type: the parts
    /// of an inferred intersection, or the proofs of the value it aliases.
    pub(super) fn inherit_initializer_proofs(
        &mut self,
        scope: &CheckerScope<'_>,
        name: &str,
        (is_var, annotation): (bool, Option<Ty>),
        init: ExprId,
        alias: Option<SmartCastAlias>,
    ) {
        if is_var || annotation.is_some() {
            return;
        }
        let Some(path) = self.visible_value_path(scope, name) else {
            return;
        };
        for constituent in self.inferred_expression_intersection(init) {
            scope.narrow_intersection(path.clone(), constituent);
        }
        let casts = alias
            .into_iter()
            .flat_map(|alias| alias.proofs)
            .map(|proof| (path.clone(), proof))
            .collect::<Vec<_>>();
        self.apply_narrowings(scope, &casts, &[], false);
    }
}

/// The members one view of a smart-cast receiver adds beside those a call selects through.
pub(super) struct BesideSmartCast {
    /// The type the members are called on.
    pub(super) view: Ty,
    /// Whether `view` is the receiver's declared type, which the value already has; a type only a
    /// cast proved is a smart cast the selected call applies.
    pub(super) declared: bool,
    pub(super) members: Vec<crate::libraries::FunctionInfo>,
}

impl Checker<'_> {
    /// The receiver's declared type when it exposes exactly the member `selected` was selected
    /// through the smart-cast receiver type `narrowed`.
    pub(super) fn unnarrowed_member_receiver(
        &self,
        scope: &CheckerScope<'_>,
        tower_rung: &MemberCallTowerRung,
        narrowed: Ty,
        selected: &crate::libraries::FunctionInfo,
    ) -> Option<Ty> {
        let declared = match (tower_rung.receiver, tower_rung.explicit_receiver) {
            (Some(receiver), _) => receiver.declared_ty,
            (None, Some(receiver)) => self.smart_cast_declared_receiver(scope, receiver)?,
            (None, None) => return None,
        };
        // A declared type unrelated to the proof stays a constituent of the smart cast, non-null
        // when the proof is: a `K?` cast to `A` is a `K & A`, and `K`'s member is called on the
        // value itself. A proof below the declaration replaces it.
        let declared = match narrowed.kind() {
            TyKind::Intersection(parts)
                if parts
                    .parts()
                    .iter()
                    .any(|&part| part == declared.definitely_non_null()) =>
            {
                declared.definitely_non_null()
            }
            _ => declared,
        };
        // A nullable declared type has no member scope of its own: the call needs the narrowing.
        if declared == narrowed
            || declared.is_nullable()
            || declared.mentions_error()
            || self.declared_by_generic_classifier(
                selected
                    .callable
                    .declaration_owner
                    .map_or(selected.callable.owner, |owner| owner.name()),
            )
        {
            return None;
        }
        let exposes_selected = self
            .stable_receiver_callables(declared, &selected.callable.name)
            .functions()
            .iter()
            .any(|candidate| {
                candidate.kind == crate::libraries::FnKind::Member
                    && crate::symbol_resolver::same_callable_declaration(candidate, selected)
            });
        // A protected member accessed through a smart cast to the accessing class is accessible
        // only through that narrowed receiver, so the call keeps it.
        let accessible = self.receiver_callable_accessible(
            selected.visibility,
            selected.callable.owner,
            declared,
            selected.callable.external_identity,
        );
        let delegated = self.delegated_below(
            declared,
            narrowed,
            &selected.callable.name,
            selected.callable.owner,
        );
        (exposes_selected && accessible && !delegated).then_some(declared)
    }

    /// The members a smart-cast receiver exposes beside those of `narrowed`, the type the call
    /// selects through, each group with the type it is called on. kotlinc collects a stable
    /// smart-cast receiver's members from the scope of the expression before the cast and from
    /// every type a cast proved: `set: Set<Any?>` cast to `Set<Long>` still offers
    /// `Set<Any?>.contains(Any?)`, and an `ArrayList<String>` cast to `MutableList<Any>` offers
    /// `add(Any)`. A member an earlier view exposes as the same declaration with the same
    /// parameters is that one candidate, read there.
    pub(super) fn members_beside_smart_cast(
        &self,
        scope: &CheckerScope<'_>,
        tower_rung: &MemberCallTowerRung,
        narrowed: Ty,
        name: &str,
        narrowed_members: &[crate::libraries::FunctionInfo],
    ) -> Vec<BesideSmartCast> {
        let Some((path, declared)) = self.smart_cast_receiver_views(scope, tower_rung) else {
            return Vec::new();
        };
        let mut views = vec![declared];
        for proven in self.lookup_intersection_narrowing(scope, &path) {
            if !views.contains(&proven) {
                views.push(proven);
            }
        }
        // Ranks count supertype distance from each view's own root. Behind every member of an
        // earlier view, a member that view overrides is the farther member of its slot and the
        // override wins, as it does in the earlier scope alone.
        let mut exposed = narrowed_members.to_vec();
        let mut groups = Vec::new();
        for (index, view) in views.into_iter().enumerate() {
            if view == narrowed || view.is_nullable() || view.mentions_error() {
                continue;
            }
            // The view's members read the receiver as an ordinary call on it would: its projected
            // arguments captured, so a member that takes an `out` element accepts nothing.
            let view = match (tower_rung.receiver, tower_rung.explicit_receiver) {
                (Some(receiver), _) => self.capture_implicit_receiver(receiver.identity, view),
                (None, Some(receiver)) => self.capture_receiver(receiver, view),
                (None, None) => continue,
            };
            let behind = exposed
                .iter()
                .map(|member| member.receiver_rank)
                .max()
                .map_or(0, |rank| rank.saturating_add(1));
            let members = self
                .stable_receiver_callables(view, name)
                .functions()
                .iter()
                .filter(|candidate| {
                    candidate.kind == crate::libraries::FnKind::Member
                        && !exposed.iter().any(|earlier| {
                            crate::symbol_resolver::same_callable_declaration(earlier, candidate)
                                && earlier.semantic_params() == candidate.semantic_params()
                        })
                })
                .cloned()
                .map(|mut member| {
                    member.receiver_rank = member.receiver_rank.saturating_add(behind);
                    member
                })
                .collect::<Vec<_>>();
            if !members.is_empty() {
                exposed.extend(members.iter().cloned());
                groups.push(BesideSmartCast {
                    view,
                    declared: index == 0,
                    members,
                });
            }
        }
        groups
    }

    /// The access path and declared type of the smart-cast receiver `tower_rung` calls on.
    fn smart_cast_receiver_views(
        &self,
        scope: &CheckerScope<'_>,
        tower_rung: &MemberCallTowerRung,
    ) -> Option<(NarrowPath, Ty)> {
        match (tower_rung.receiver, tower_rung.explicit_receiver) {
            (Some(receiver), _) => {
                let path = NarrowPath::root_only(PathRoot::Receiver(receiver.identity));
                self.path_has_narrowing_fact(scope, &path).then_some(())?;
                Some((path, receiver.declared_ty))
            }
            (None, Some(receiver)) => {
                // Only a value a flow fact narrowed has an expression before the cast: a read
                // whose type merely differs from its declaration (a lambda parameter typed by a
                // captured intersection) is not a smart cast.
                let path = self.flow_read_path(receiver)?;
                self.path_has_narrowing_fact(scope, &path).then_some(())?;
                let declared = self.smart_cast_declared_receiver(scope, receiver)?;
                Some((path, declared))
            }
            (None, None) => None,
        }
    }

    /// Whether a flow fact, not just the read's own type, narrowed the value on `path`.
    fn path_has_narrowing_fact(&self, scope: &CheckerScope<'_>, path: &NarrowPath) -> bool {
        if !self.lookup_intersection_narrowing(scope, path).is_empty() {
            return true;
        }
        match (&path.root, path.segments.is_empty()) {
            (PathRoot::Value(identity), true) => self
                .visible_flow_value(scope, *identity)
                .is_some_and(|(name, _)| self.local_narrowing(scope, &name).is_some()),
            _ => self.lookup_path_narrowing(scope, path).is_some(),
        }
    }

    /// The type an explicit receiver read had before the smart cast that narrowed it.
    fn smart_cast_declared_receiver(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
    ) -> Option<Ty> {
        let path = self.flow_read_path(receiver)?;
        match (&path.root, path.segments.is_empty()) {
            (PathRoot::Receiver(identity), true) => self
                .implicit_receivers(scope)
                .into_iter()
                .find(|candidate| candidate.identity == *identity)
                .map(|candidate| candidate.declared_ty),
            (PathRoot::Value(identity), true) => self
                .local_properties
                .declared_before_initializer(*identity)
                .or_else(|| StablePathRead::new(self).declared_ty(scope, &path)),
            _ => StablePathRead::new(self).declared_ty(scope, &path),
        }
    }
}

impl Checker<'_> {
    /// Records the types a `==` compares its smart-cast stable operands at. kotlinc compares two
    /// numbers at their smart-cast types when one is converted to the promoted comparison type
    /// (`Int` with `Long` at `Long`, `Byte` with `Byte` at `Int`). A `Float` or `Double` comparison
    /// (by IEEE 754) keeps an operand declared as a nullable floating type and reads any other at
    /// its smart-cast type. Any other `==` takes its operands as the `Any?` arguments of `equals`,
    /// at the types they had before smart casts: `n == 8` after `n is Int` with `n: Any?` compares
    /// `Any?` with `Int`, and after `n != null` with `n: Int?` it compares `Int?` with `Int`.
    pub(super) fn check_equality_expression(
        &mut self,
        scope: &CheckerScope<'_>,
        equality: ExprId,
        operator: crate::ast::BinOp,
        operands: [(ExprId, Ty); 2],
    ) -> Ty {
        self.equality_operand_types.remove(&equality);
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let declared = operands.map(|(operand, actual)| {
            self.unnarrowed_read_type(scope, operand, (actual, any), true)
        });
        let actual = operands.map(|(_, actual)| actual);
        let original = [0, 1].map(|side| declared[side].unwrap_or(actual[side]));
        // Compatibility uses every type proved for a stable operand. Its emitted read still
        // uses the ordinary representation selected below.
        let narrowed = operands.map(|(operand, actual)| {
            self.receiver_intersection_view(scope, operand)
                .unwrap_or(actual)
        });
        let numeric = |ty: Ty| {
            let ty = ty.canonical_semantic();
            ty.nullable_primitive().unwrap_or(ty)
        };
        let (lhs, rhs) = (numeric(actual[0]), numeric(actual[1]));
        let classified = match Ty::promote(lhs, rhs) {
            // IEEE 754 equality keeps any smart-cast operand of the comparison's floating type at
            // the nullable wrapper (`Float?`/`Double?`) whenever its pre-smart-cast declaration was
            // nullable (`Any?`, `Number?`, `Double?`), and reads every other operand at its
            // smart-cast type.
            Some(comparison @ (Ty::Float | Ty::Double)) => [0, 1].map(|side| {
                if numeric(actual[side]) == comparison
                    && declared[side].is_some_and(Ty::is_nullable)
                {
                    Ty::nullable(comparison)
                } else {
                    actual[side]
                }
            }),
            // A number converted to the comparison type is read at its smart-cast type.
            Some(comparison) if [lhs, rhs] != [comparison; 2] => actual,
            _ => [0, 1].map(|side| declared[side].unwrap_or(actual[side])),
        };
        // A call or member access operand's own record is its receiver's, never its value's.
        for (side, (operand, _)) in operands.into_iter().enumerate() {
            if self.unnarrowed_read_path(operand, true).is_some() {
                let unnarrowed = (classified[side] != actual[side]).then_some(classified[side]);
                self.record_unnarrowed_read(operand, unnarrowed);
            }
        }
        if classified != actual {
            self.equality_operand_types.insert(equality, classified);
        }
        self.check_equality_operands(scope, equality, operator, actual, original, narrowed)
    }

    /// Records the declared type of a smart-cast stable value read as `argument`, when the
    /// parameter type `expected` already accepts it and the narrowed `actual` differs.
    pub(super) fn record_unnarrowed_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        actual: Ty,
        expected: Ty,
    ) {
        if self.unnarrowed_read_path(argument, false).is_some() {
            let declared = self.unnarrowed_read_type(scope, argument, (actual, expected), false);
            self.record_unnarrowed_read(argument, declared);
        }
    }

    /// A value whose smart cast only adds a type beside its declared one, destructured through
    /// components the declared type already has, is read at that declared type: kotlinc keeps no
    /// cast and no temporary for it. A cast to a subtype still narrows the value itself.
    pub(super) fn record_unnarrowed_destructure_source(
        &mut self,
        scope: &CheckerScope<'_>,
        (initializer, actual): (ExprId, Ty),
        components: &[super::ResolvedCall],
    ) {
        if self
            .receiver_intersection_view(scope, initializer)
            .is_none()
        {
            return;
        }
        let Some(path) = self.unnarrowed_read_path(initializer, false) else {
            return;
        };
        let Some(declared) = StablePathRead::new(self)
            .declared_ty(scope, &path)
            .filter(|declared| !declared.is_nullable() && !components.is_empty())
        else {
            return;
        };
        let source = self.fed_source();
        let declared_has_all = components.iter().all(|component| match component {
            super::ResolvedCall::Member(member) => {
                self.receiver_is_assignable(declared, member.receiver)
            }
            super::ResolvedCall::Extension(call) => {
                call.callable.params.first().is_some_and(|&receiver| {
                    crate::symbol_resolver::ReceiverMro::new(&source, declared)
                        .binding_receiver(&source, receiver)
                        .is_some()
                })
            }
            _ => false,
        });
        drop(source);
        if declared_has_all {
            self.record_unnarrowed_argument(scope, initializer, actual, declared);
        }
    }

    /// The declared type of a smart-cast stable value that is the branch of a conditional whose
    /// expectation a declaration's result gave (a return type): kotlinc reads such
    /// a branch at its declared type when the expectation accepts it, where a call argument keeps
    /// the branch's smart cast.
    pub(super) fn declared_branch_read(
        &mut self,
        scope: &CheckerScope<'_>,
        branch: ExprId,
        actual: Ty,
        expected: Ty,
    ) -> Option<Ty> {
        let declared_conditional =
            self.conditional_flow
                .expectation_frames
                .last()
                .is_some_and(|frame| {
                    frame.is_declared()
                        && matches!(
                            self.file.expr(frame.expression()),
                            crate::ast::Expr::If { .. } | crate::ast::Expr::When { .. }
                        )
                });
        // A scalar smart cast is read as the scalar: the conditional joins its arms as that
        // primitive and boxes once, where a declared read would join them as the reference.
        // `Any` fixes no branch type: kotlinc types the conditional by its branches' own types,
        // so each read stays narrowed.
        if !declared_conditional
            || matches!(expected.non_null().kind(), TyKind::Obj(name, _)
                if crate::types::same(name, crate::types::wk::any()))
            || !actual.is_reference()
            || self.unnarrowed_read_path(branch, false).is_none()
        {
            return None;
        }
        self.record_unnarrowed_argument(scope, branch, actual, expected);
        self.unnarrowed_reads.dispatch_calls.get(&branch).copied()
    }

    /// Keep `narrowed`, the type `branch` has before it is read at its declared type.
    pub(super) fn record_branch_flow_type(&mut self, branch: ExprId, narrowed: Ty) {
        self.unnarrowed_reads
            .branch_flow_types
            .insert(branch, narrowed);
    }

    /// Record the type `conditional` has when its `branches` are read narrowed, when any of them
    /// is read at its declared type: kotlinc types the conditional by its branches' own types,
    /// whatever type each is read at, so a variable assigned the conditional is smart cast to it.
    pub(super) fn record_conditional_flow_type(
        &mut self,
        conditional: ExprId,
        branches: impl IntoIterator<Item = (ExprId, Ty)>,
    ) {
        let mut any = false;
        let mut joined: Option<Ty> = None;
        for (branch, ty) in branches {
            let flow = self
                .unnarrowed_reads
                .branch_flow_types
                .get(&branch)
                .copied();
            any |= flow.is_some();
            let flow = flow.unwrap_or(ty);
            joined = match joined {
                None => Some(flow),
                Some(previous) => {
                    super::conditional_branch::common_value_supertype(self, previous, flow)
                }
            };
            if joined.is_none() {
                return;
            }
        }
        if let (true, Some(joined)) = (any, joined) {
            self.unnarrowed_reads
                .conditional_flow_types
                .insert(conditional, joined);
        }
    }

    /// The type a variable assigned `value` is smart cast to: the conditional's own flow type where
    /// [`Self::record_conditional_flow_type`] kept one, else `value`'s recorded type for `expected`.
    pub(super) fn recorded_assigned_value_type(
        &mut self,
        scope: &CheckerScope<'_>,
        value: ExprId,
        value_ty: Ty,
        expected: Ty,
    ) -> Ty {
        let recorded = self.recorded_expression_type_for_expected(scope, value, value_ty, expected);
        // Branches cast to an unrelated type join to their declared type, which the written
        // value already has: their cast types alone would join to less.
        self.unnarrowed_reads
            .conditional_flow_types
            .get(&value)
            .copied()
            .filter(|&flow| self.receiver_is_assignable(flow, expected))
            .unwrap_or(recorded)
    }

    /// The type the value a `return` hands to its function has at that boundary. A smart-cast
    /// stable value is read at its declared type when the function's result type already accepts
    /// it, as a call argument is: kotlinc narrows it only where its consumer needs the narrower
    /// type.
    pub(super) fn returned_value_type(
        &mut self,
        scope: &CheckerScope<'_>,
        value: ExprId,
        checked: Ty,
        expected: Ty,
    ) -> Ty {
        self.record_unnarrowed_argument(scope, value, checked, expected);
        self.recorded_expression_type_for_expected(scope, value, checked, expected)
    }

    /// The type of the operand of a cast. A cast takes its operand as `Any?`, so kotlinc casts a
    /// smart-cast stable value from the value itself, not from its smart-cast view: after
    /// `list !is MutableList<*>` returns, `list as MutableList<String>` reads `list` again for the
    /// cast instead of keeping the null check's operand. A safe cast keeps the smart-cast view: it
    /// stores that view in its temporary and tests the temporary.
    pub(super) fn type_operator_operand(
        &mut self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        safe: bool,
    ) -> Ty {
        let actual = self.expr(scope, operand);
        if !safe {
            self.record_unnarrowed_argument(
                scope,
                operand,
                actual,
                Ty::nullable(Ty::obj("kotlin/Any")),
            );
        }
        self.record_unnarrowed_receiver_operand(scope, operand, actual);
        actual
    }

    /// A cast operand that reads `this` (or another receiver) through a flow smart cast keeps its
    /// declared type under the cast, as a smart-cast value read does: kotlinc binds the smart-cast
    /// receiver to a temporary there instead of reading it again.
    fn record_unnarrowed_receiver_operand(
        &mut self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        actual: Ty,
    ) {
        let Some(path) = self
            .flow_read_path(operand)
            .filter(|path| path.segments.is_empty() && matches!(path.root, PathRoot::Receiver(_)))
        else {
            return;
        };
        let declared = StablePathRead::new(self)
            .declared_ty(scope, &path)
            .filter(|&declared| declared != actual && !declared.mentions_error());
        if declared.is_some() {
            self.record_unnarrowed_read(operand, declared);
        }
    }

    /// Check the operand of a cast (`as` / `as?`) and resolve the cast target it is checked against.
    /// When the operand is a generic call whose result is a bare type parameter its arguments
    /// cannot bind (`fun <T> f(): T` in `f() as Int?`), the cast target is the operand's expected
    /// type, so the formal binds to it as it does for an assignment to that type.
    pub(super) fn type_cast_operand(
        &mut self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        target_ref: &crate::ast::TypeRef,
        safe: bool,
    ) -> (Ty, Ty) {
        let mut actual = self.type_operator_operand(scope, operand, safe);
        let target = self.with_unchecked_outermost_bounds(target_ref, |checker| {
            checker.runtime_type_ref_ty(scope, target_ref)
        });
        if target.contains_error() {
            return (actual, target);
        }
        if actual.non_null().is_ty_param()
            && self
                .selected_generic_calls
                .get(&operand)
                .is_some_and(|selected| !selected.arguments().iter().all(Option::is_some))
        {
            let expected = if safe { Ty::nullable(target) } else { target };
            actual = self.expr_expected(scope, operand, expected);
            if !safe {
                self.record_unnarrowed_argument(
                    scope,
                    operand,
                    actual,
                    Ty::nullable(Ty::obj("kotlin/Any")),
                );
            }
        }
        (actual, target)
    }

    /// Records the type the value read `read` has where it is used before its smart cast, or that
    /// it has none. Only a read [`Self::unnarrowed_read_path`] accepts is recorded here: any other
    /// expression's record is its receiver's.
    fn record_unnarrowed_read(&mut self, read: ExprId, declared: Option<Ty>) {
        match declared {
            Some(declared) => self.unnarrowed_reads.dispatch_calls.insert(read, declared),
            None => self.unnarrowed_reads.dispatch_calls.remove(&read),
        };
    }

    /// The access path of `read` when it is a bare value read, or also a top-level property read
    /// when `top_level`.
    fn unnarrowed_read_path(&self, read: ExprId, top_level: bool) -> Option<NarrowPath> {
        self.flow_read_path(read)
            .filter(|path| path.segments.is_empty())
            .filter(|path| match path.root {
                PathRoot::Value(_) => true,
                PathRoot::TopLevel(_) | PathRoot::BackingField { .. } => top_level,
                PathRoot::Receiver(_) => false,
            })
    }

    /// The declared type of the smart-cast bare value read `argument` (or also a top-level
    /// property read when `top_level`) whose narrowed type `actual` differs from it, where
    /// `expected` accepts it. An equality operand keeps a top-level property's declared type, but
    /// a call argument reads it at its smart-cast type. A member access keys its own receiver's
    /// record, so it never has one here.
    fn unnarrowed_read_type(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        (actual, expected): (Ty, Ty),
        top_level: bool,
    ) -> Option<Ty> {
        let path = self.unnarrowed_read_path(argument, top_level)?;
        StablePathRead::new(self)
            .declared_ty(scope, &path)
            .filter(|&declared| {
                declared != actual
                    && !declared.mentions_error()
                    && !expected.mentions_error()
                    && self.receiver_is_assignable(declared, expected)
            })
    }
}

impl Checker<'_> {
    /// [`Self::unnarrowed_member_receiver`] for the property `name` read or written through the
    /// smart-cast explicit receiver of type `narrowed`, recorded for checked FIR under the access.
    /// `(access, receiver)` names the access expression and its receiver.
    pub(super) fn unnarrowed_explicit_property_receiver(
        &mut self,
        scope: &CheckerScope<'_>,
        (access, receiver): (ExprId, ExprId),
        narrowed: Ty,
        name: &str,
        write: bool,
    ) -> Option<Ty> {
        let declared = self
            .smart_cast_declared_receiver(scope, receiver)
            .and_then(|declared| {
                self.unnarrowed_property_receiver(declared, narrowed, name, write)
            });
        match declared {
            Some(declared) => self
                .unnarrowed_reads
                .dispatch_calls
                .insert(access, declared),
            None => self.unnarrowed_reads.dispatch_calls.remove(&access),
        };
        declared
    }

    /// `declared` when a smart cast of it to `narrowed` exposes no property `name` of its own:
    /// both types select the same declaration with the same type, accessible through `declared`.
    pub(super) fn unnarrowed_property_receiver(
        &self,
        declared: Ty,
        narrowed: Ty,
        name: &str,
        write: bool,
    ) -> Option<Ty> {
        if declared == narrowed || declared.is_nullable() || declared.mentions_error() {
            return None;
        }
        let resolver = self.resolver();
        let select = |receiver| {
            if write {
                resolver.select_member_property_write_applicable_where(receiver, name, |property| {
                    (property.context_count == 0).then_some((true, 0))
                })
            } else {
                resolver.select_member_property(receiver, name)
            }
        };
        let through_declared = select(declared)?;
        let through_narrowed = select(narrowed)?;
        let (Some(left), Some(right)) = (&through_declared.property, &through_narrowed.property)
        else {
            return None;
        };
        let same_declaration = match (left.stable_declaration, right.stable_declaration) {
            (Some(left), Some(right)) => left == right,
            _ => {
                left.owner == right.owner
                    && left.name == right.name
                    && left.getter.descriptor == right.getter.descriptor
            }
        };
        // A `val` initialized through `this` has no setter: its write is judged as its read is.
        let setter = left.setter.as_deref().filter(|_| write);
        let visibility = if setter.is_some() {
            left.setter_visibility
        } else {
            left.visibility
        };
        let accessible = self.receiver_property_accessible(
            visibility,
            left.owner,
            declared,
            left.getter.external_identity,
        );
        let accessor = setter.unwrap_or(&left.getter);
        (same_declaration
            && accessible
            && !self.java_accessor_override(declared, narrowed, accessor)
            && !self.delegated_below(declared, narrowed, name, left.owner)
            && through_declared.ty == through_narrowed.ty
            && !self.declared_by_generic_classifier(
                left.getter
                    .declaration_owner
                    .map_or(left.owner, |owner| owner.name()),
            ))
        .then_some(declared)
    }

    /// Whether a Java class between `declared` and `narrowed` overrides the property `accessor`
    /// with its own method (`NullPointerException.getMessage` for `Throwable.message`): a Java
    /// method of the accessor's JVM name and arity that `narrowed` exposes and `declared` does not.
    /// kotlinc reads it as an override of the property, so the access needs the narrowed class.
    fn java_accessor_override(
        &self,
        declared: Ty,
        narrowed: Ty,
        accessor: &crate::libraries::LibraryCallable,
    ) -> bool {
        let name = accessor.physical_name.as_deref().unwrap_or(&accessor.name);
        let methods = |receiver| {
            self.stable_receiver_callables(receiver, name)
                .functions()
                .iter()
                .filter(|method| {
                    method.kind == crate::libraries::FnKind::Member
                        && method.callable.params.len() == accessor.params.len()
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let through_declared = methods(declared);
        methods(narrowed).iter().any(|method| {
            !through_declared
                .iter()
                .any(|exposed| crate::symbol_resolver::same_callable_declaration(exposed, method))
        })
    }

    /// Whether a source class in `narrowed`'s hierarchy, below `declared`'s classifier, delegates
    /// an interface whose member `name` of `owner` it so overrides (`class IC(i: I) : I by i`
    /// overrides `I.ok`): the generated forwarder is the narrowed class's own declaration.
    fn delegated_below(&self, declared: Ty, narrowed: Ty, name: &str, owner: TypeName) -> bool {
        let (Some(index), Some(root)) = (self.resolved_index, narrowed.obj_internal()) else {
            return false;
        };
        let top = declared.nominal_classifier();
        let mut pending = vec![root];
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(classifier) = pending.pop() {
            if Some(classifier) == top || !seen.insert(classifier) {
                continue;
            }
            let header = index
                .classifier_declaration(classifier)
                .and_then(|declaration| index.classifier_header(declaration));
            let delegates = header.is_some_and(|header| {
                header.interface_delegations.iter().any(|delegation| {
                    delegation.members.iter().any(|member| match member {
                        ResolvedDelegatedMember::Function(function) => {
                            &*function.name == name
                                && function.overridden.iter().any(|over| over.owner == owner)
                        }
                        ResolvedDelegatedMember::Property(property) => {
                            &*property.name == name
                                && property.overridden.iter().any(|over| over.owner == owner)
                        }
                    })
                })
            });
            if delegates {
                return true;
            }
            if let Some(info) = self.fed_source().classifier(classifier) {
                pending.extend(info.supertypes.iter());
            }
        }
        false
    }

    /// Whether `owner`, the classifier declaring a selected member, has type parameters. An
    /// unknown owner counts as generic, so the narrowed receiver is kept.
    fn declared_by_generic_classifier(&self, owner: TypeName) -> bool {
        self.fed_source()
            .classifier(owner)
            .is_none_or(|classifier| !classifier.type_params.is_empty())
    }
}

impl Checker<'_> {
    /// The view of the implicit `receiver` a bare read of property `name` goes through: its
    /// declared type when a smart cast adds no property of that name, else the flow intersection's
    /// projection.
    pub(super) fn implicit_property_receiver_view(
        &self,
        receiver: super::ImplicitReceiver,
        name: &str,
    ) -> super::ImplicitReceiver {
        match self.unnarrowed_property_receiver(receiver.declared_ty, receiver.ty, name, false) {
            Some(declared) => super::ImplicitReceiver {
                ty: declared,
                ..receiver
            },
            None => self.implicit_intersection_property_view(receiver, name),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{Expr, ExprId};
    use crate::diag::DiagSink;
    use crate::types::Ty;

    #[test]
    fn cast_operand_binds_return_only_formal_for_as_and_safe_cast() {
        let source = "\
fun <T> take(x: Any?): T = x as T
fun ok1(a: Any?): Int = take(a) as Int
fun ok2(a: Any?): Int? = take(a) as Int?
fun ok3(a: Any?): Int? = take(a) as? Int
";
        let mut diagnostics = DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
        let operands = file
            .expr_arena
            .iter()
            .filter_map(|expr| {
                let Expr::As { operand, .. } = expr else {
                    return None;
                };
                matches!(
                    file.expr(*operand),
                    Expr::Call { callee, .. }
                        if matches!(file.expr(*callee), Expr::Name(name) if name == "take")
                )
                .then_some(*operand)
            })
            .collect::<Vec<ExprId>>();
        assert_eq!(operands.len(), 3);
        let committed = operands
            .iter()
            .map(|operand| {
                info.selected_generic_calls
                    .get(operand)
                    .map(|selected| selected.arguments().to_vec())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            committed,
            vec![
                Some(vec![Some(Ty::Int)]),
                Some(vec![Some(Ty::nullable(Ty::Int))]),
                Some(vec![Some(Ty::nullable(Ty::Int))]),
            ]
        );
    }

    #[test]
    fn cast_operand_leaves_constructed_generic_cast_unbound() {
        let source = "\
class Box<T>
fun <T> mk(): Box<T> = Box()
fun bad(): Box<String> = mk() as Box<String>
";
        let mut diagnostics = DiagSink::new();
        let (file, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        let info = info.expect("checked TypeInfo");
        let mk_call = file
            .expr_arena
            .iter()
            .enumerate()
            .find_map(|(index, expr)| {
                matches!(
                    expr,
                    Expr::Call { callee, .. }
                        if matches!(file.expr(*callee), Expr::Name(name) if name == "mk")
                )
                .then_some(ExprId(index as u32))
            })
            .expect("mk call");
        assert_eq!(
            info.selected_generic_calls
                .get(&mk_call)
                .map(|selected| selected.arguments().to_vec()),
            Some(vec![None])
        );
        assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    }
}
