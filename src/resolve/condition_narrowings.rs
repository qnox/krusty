//! The type statements a condition proves for the region it guards.
//!
//! One collection walks the condition's shape (`!`, `&&`/`||`, a comparison with a Boolean
//! literal) down to the leaves each proof kind answers for: a contract effect of a call, the
//! implications of a stable value the condition reads, a smart cast and an `as` cast. The result
//! keeps only the minimal set of types proved for each path.

use super::*;
use crate::types::TyKind;

impl Checker<'_> {
    pub(super) fn condition_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        cond: ExprId,
        truth: bool,
    ) -> (Vec<FlowNarrowing>, Vec<DeclinedFlowNarrowing>) {
        let mut candidates = Vec::new();
        let mut declined = Vec::new();
        self.collect_condition_narrowings(scope, cond, truth, &mut candidates, &mut declined);
        let nonnull: crate::fx_hash::HashSet<NarrowPath> = candidates
            .iter()
            .filter_map(|(path, ty)| (!ty.is_nullable()).then_some(path.clone()))
            .collect();
        let mut result: Vec<(NarrowPath, Ty)> = Vec::new();
        for (path, ty) in candidates {
            let ty = match ty.kind() {
                TyKind::Nullable(inner) if nonnull.contains(&path) && !inner.is_unsigned() => inner,
                _ => ty,
            };
            let matching = result
                .iter()
                .enumerate()
                .filter_map(|(index, (existing, current))| {
                    (*existing == path).then_some((index, *current))
                })
                .collect::<Vec<_>>();
            if matching.is_empty() {
                result.push((path, ty));
                continue;
            }
            let context = crate::assignable::TyCtx::new();
            // Keep the minimal set of proven types. Comparable facts collapse to the narrower one;
            // unrelated facts form a real flow intersection and must both survive. Treating that
            // case as a conflict discarded `A & B` entirely and made every member unresolved.
            if matching
                .iter()
                .any(|(_, current)| crate::assignable::is_subtype(&context, self, *current, ty))
            {
                continue;
            }
            let dominated = matching
                .into_iter()
                .filter_map(|(index, current)| {
                    crate::assignable::is_subtype(&context, self, ty, current).then_some(index)
                })
                .collect::<crate::fx_hash::HashSet<_>>();
            if !dominated.is_empty() {
                result = result
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, entry)| (!dominated.contains(&index)).then_some(entry))
                    .collect();
            }
            result.push((path, ty));
        }
        (result, declined)
    }

    /// The facts that hold whichever alternative was taken: a path narrowed by every alternative is
    /// narrowed to the common supertype of the types the alternatives proved for it
    /// (`is A, is B` and `x is A || x is B` both prove the supertype `A` and `B` share).
    pub(super) fn joined_alternative_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        alternatives: &[Vec<FlowNarrowing>],
    ) -> Vec<FlowNarrowing> {
        let Some((first, rest)) = alternatives.split_first() else {
            return Vec::new();
        };
        let mut joined: Vec<FlowNarrowing> = Vec::new();
        for (path, _) in first {
            if joined.iter().any(|(seen, _)| seen == path) {
                continue;
            }
            // The declared type an alternative restates beside its proof is no proof of its own.
            let declared = StablePathRead::new(self)
                .declared_ty(scope, path)
                .map(Ty::non_null);
            let proven = |alternative: &Vec<FlowNarrowing>| {
                let mut types = alternative
                    .iter()
                    .filter(|(candidate, _)| candidate == path)
                    .map(|&(_, ty)| ty)
                    .collect::<Vec<_>>();
                if types.len() > 1 {
                    types.retain(|&ty| Some(ty) != declared);
                }
                match types.as_slice() {
                    [] => None,
                    [ty] => Some(*ty),
                    _ => Some(self.intersection_of(&types)),
                }
            };
            let Some(mut ty) = proven(first) else {
                continue;
            };
            let mut common = true;
            for alternative in rest {
                match proven(alternative).and_then(|other| {
                    super::conditional_branch::common_value_supertype(self, ty, other)
                }) {
                    Some(next) => ty = next,
                    None => {
                        common = false;
                        break;
                    }
                }
            }
            // A join no site can name stays unproven here, as kotlinc keeps `Any` for a shared
            // supertype the use site cannot see.
            let nameable = ty.non_null().obj_internal().is_none_or(|classifier| {
                self.inaccessible_classifier_reference(classifier).is_none()
            });
            // A join that only restates a supertype of the declared classifier adds no member the
            // declaration lacks, and would replace its type arguments (`A<T>` for `A<out Number>`).
            // It still proves non-nullness when the declaration admits null.
            let adds_members = match (
                StablePathRead::new(self)
                    .declared_ty(scope, path)
                    .and_then(|declared| declared.non_null().obj_internal()),
                ty.non_null().obj_internal(),
            ) {
                (Some(declared), Some(joined)) => {
                    // Classifiers alone: every type argument is a star on both sides.
                    let stars = |classifier: TypeName, arity: usize| {
                        let any = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
                        Ty::obj_args_name(classifier, &vec![Ty::star_projection(any); arity])
                    };
                    let declared_arity = StablePathRead::new(self)
                        .declared_ty(scope, path)
                        .map_or(0, |declared| declared.non_null().type_args().len());
                    let drops_null = StablePathRead::new(self)
                        .declared_ty(scope, path)
                        .is_some_and(|declared| declared.is_nullable() && !ty.is_nullable());
                    drops_null
                        || !crate::assignable::is_subtype(
                            &crate::assignable::TyCtx::new(),
                            self,
                            stars(declared, declared_arity),
                            stars(joined, ty.non_null().type_args().len()),
                        )
                }
                _ => true,
            };
            if common && nameable && adds_members && ty.non_null() != Ty::obj("kotlin/Any") {
                joined.push((path.clone(), ty));
            }
        }
        joined
    }

    pub(super) fn collect_condition_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        cond: ExprId,
        truth: bool,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        // `!cond` flips the branch facts: the narrowings of `cond`-false hold when `!cond` is true
        // (and vice versa). Recursing with a flipped `truth` also yields De Morgan for `!(a && b)` /
        // `!(a || b)` through the combine rule below.
        if let Expr::Unary {
            op: UnOp::Not,
            operand,
        } = self.file.expr(cond).clone()
        {
            self.collect_condition_narrowings(scope, operand, !truth, out, declined);
            return;
        }
        if let Expr::Binary { op, lhs, rhs, .. } = self.file.expr(cond).clone() {
            if matches!(op, BinOp::Eq | BinOp::Ne) {
                for (condition, literal) in [(lhs, rhs), (rhs, lhs)] {
                    let Expr::BoolLit(literal) = self.file.expr(literal) else {
                        continue;
                    };
                    let condition_ty = self.expr_types[condition.0 as usize];
                    if condition_ty.non_null() != Ty::Boolean {
                        continue;
                    }
                    let equals_literal = (op == BinOp::Eq) == truth;
                    // A nullable Boolean can differ from either literal by being null.
                    if equals_literal || !condition_ty.upper_bound_admits_null() {
                        self.collect_condition_narrowings(
                            scope,
                            condition,
                            *literal == equals_literal,
                            out,
                            declined,
                        );
                    }
                    // Projecting the Boolean value must not discard facts established by the
                    // equality expression itself. In particular, a true `x?.p == true` also
                    // proves that the safe-call receiver `x` was non-null.
                    out.extend(self.smartcast_narrowings(scope, cond, !truth, declined));
                    return;
                }
            }
            let combines = (truth && op == BinOp::And) || (!truth && op == BinOp::Or);
            if combines {
                self.collect_condition_narrowings(scope, lhs, truth, out, declined);
                self.collect_condition_narrowings(scope, rhs, truth, out, declined);
                return;
            }
            // `a || b` true (and `a && b` false) proves what holds on either side, so a path both
            // sides narrow is known to be their common supertype. The facts the whole condition proves
            // regardless (a definitely evaluated `as` cast) are collected below as for any condition.
            let alternatives = (truth && op == BinOp::Or) || (!truth && op == BinOp::And);
            if alternatives {
                let (mut left, mut right) = (Vec::new(), Vec::new());
                self.collect_condition_narrowings(scope, lhs, truth, &mut left, declined);
                self.collect_condition_narrowings(scope, rhs, truth, &mut right, declined);
                out.extend(self.joined_alternative_narrowings(scope, &[left, right]));
            }
        }
        self.contract_condition_narrowings(scope, cond, truth, out, declined);
        self.implied_condition_narrowings(scope, cond, truth, out, declined);
        out.extend(self.smartcast_narrowings(scope, cond, !truth, declined));
        self.as_cast_narrowings(scope, cond, out);
    }

    /// What `lhs == rhs` proves where it holds, shared by an `==` condition and a `when` subject
    /// compared with an arm's value. `x == v` holds only when `x` equals a value that cannot be
    /// null, so `x` is non-null where the equality is known; for a safe-call chain (`x?.p == v`)
    /// that proves every `?.` receiver non-null.
    pub(super) fn equality_holds_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        lhs: ExprId,
        rhs: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        self.equality_holds_narrowings_impl(scope, lhs, rhs, out, declined, None);
    }

    pub(super) fn equality_holds_narrowings_at(
        &self,
        scope: &CheckerScope<'_>,
        lhs: ExprId,
        rhs: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: crate::diag::Span,
    ) {
        self.equality_holds_narrowings_impl(scope, lhs, rhs, out, declined, Some(site));
    }

    fn equality_holds_narrowings_impl(
        &self,
        scope: &CheckerScope<'_>,
        lhs: ExprId,
        rhs: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Option<crate::diag::Span>,
    ) {
        let never_null = |expression: ExprId| {
            self.expr_types
                .get(expression.0 as usize)
                .is_some_and(|ty| {
                    !ty.mentions_error() && !ty.admits_null() && !ty.upper_bound_admits_null()
                })
        };
        if never_null(rhs) {
            let check_site = site.unwrap_or_else(|| self.span(lhs));
            self.null_check_narrowings_at(scope, lhs, out, declined, check_site);
        }
        if never_null(lhs) {
            let check_site = site.unwrap_or_else(|| self.span(rhs));
            self.null_check_narrowings_at(scope, rhs, out, declined, check_site);
        }
        // When equality is known to hold, the compiler-known bound of the `equals` selected for
        // the left operand proves the right operand has that classifier. The right operand's own
        // `equals` is never selected, so it narrows nothing.
        if let Some(narrowing) = self.equality_bound_narrowing(scope, lhs, rhs, false) {
            out.push(narrowing);
        }
    }

    /// What an equality or identity comparison proves in the branch where it holds (`for_else` =
    /// the FALSE branch).
    pub(super) fn comparison_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        op: BinOp,
        (lhs, rhs): (ExprId, ExprId),
        for_else: bool,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        if !matches!(op, BinOp::Ne | BinOp::Eq | BinOp::RefNe | BinOp::RefEq) {
            return;
        }
        // `x != null` (then-branch) / `x == null` (else-branch) narrows `T?` to `T`; the opposite
        // branch proves the operand null and narrows it to `Nothing?`.
        let operand = match (self.file.expr(lhs), self.file.expr(rhs)) {
            (_, Expr::NullLit) => Some(lhs),
            (Expr::NullLit, _) => Some(rhs),
            _ => None,
        };
        let negated = matches!(op, BinOp::Ne | BinOp::RefNe);
        if let Some(operand) = operand {
            if negated != for_else {
                self.null_check_narrowings(scope, operand, out, declined);
            } else {
                self.null_branch_narrowings(scope, operand, out, declined);
            }
        } else if negated == for_else {
            self.equality_holds_narrowings(scope, lhs, rhs, out, declined);
            if matches!(op, BinOp::RefEq | BinOp::RefNe) {
                self.identity_narrowings(scope, lhs, rhs, out, declined);
            }
        }
    }

    /// `first` and `second` apply one classifier to arguments that make neither a subtype of the
    /// other.
    fn parameterizes_apart(&self, first: Ty, second: Ty) -> bool {
        let (first, second) = (first.non_null(), second.non_null());
        first
            .obj_internal()
            .is_some_and(|classifier| second.obj_internal() == Some(classifier))
            && !self.receiver_is_assignable(first, second)
            && !self.receiver_is_assignable(second, first)
    }

    /// `lhs === rhs` also makes both operands one value, so an operand has the other operand's
    /// type too. Two operands that may both be null prove nothing this way. An operand that can't
    /// smart-cast records the proof, so the use that needed it reports why.
    fn identity_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        lhs: ExprId,
        rhs: ExprId,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        let read = |expression: ExprId| {
            self.expr_types
                .get(expression.0 as usize)
                .copied()
                .filter(|ty| !ty.mentions_error())
        };
        let (Some(lhs_ty), Some(rhs_ty)) = (read(lhs), read(rhs)) else {
            return;
        };
        let may_be_null = |ty: Ty| ty.admits_null() || ty.upper_bound_admits_null();
        if may_be_null(lhs_ty) && may_be_null(rhs_ty) {
            return;
        }
        for (operand, own_ty, other_ty) in [(lhs, lhs_ty, rhs_ty), (rhs, rhs_ty, lhs_ty)] {
            if matches!(other_ty.non_null(), Ty::Nothing | Ty::Null) {
                continue;
            }
            let Some(path) = self.expr_access_path(operand) else {
                continue;
            };
            // A supertype of what the operand already reads as adds nothing to it.
            let proven = other_ty.non_null();
            if self.receiver_is_assignable(own_ty, proven) {
                continue;
            }
            let site = self.span(operand);
            if self.is_proof_stable_or_decline(scope, &path, proven, declined, site) {
                out.push((path.clone(), proven));
                // Another, unrelated parameterization of the operand's own classifier comes after
                // it, as kotlinc orders the intersection: inference takes the operand's own type
                // arguments, and the proof stays a constituent for the uses that need it. The
                // last proof applied is the one a read sees.
                if self.parameterizes_apart(own_ty, proven) {
                    out.push((path, own_ty.non_null()));
                }
            } else if self.unstable_property_read_ty(scope, &path, site).is_some() {
                declined.push(DeclinedFlowNarrowing::Property {
                    path,
                    target: proven,
                });
            }
        }
    }
}
