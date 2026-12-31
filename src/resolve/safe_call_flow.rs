//! What proving a stable value non-null or null proves.
//!
//! A null check on a stable value applies the value's own proof and the implications recorded
//! where the value was bound (`value_implications`): after `val result = origin?.selector`,
//! proving `result` non-null proves `origin` non-null, and after `val selector = selectorFor(s)`
//! it proves the conclusion of the call's `returnsNotNull()` effect. Every consumer of a non-null
//! proof (`!= null`, `!!`, a `?.` receiver, `?: return`, `requireNotNull`) goes through
//! [`Checker::null_proof_or_decline`], and every consumer of a null proof through
//! [`Checker::implied_null_narrowings`].

use crate::ast::{Expr, ExprId};
use crate::diag::Span;
use crate::types::{Ty, TyKind};

use super::scope::{ImplyingQuestion, NarrowPath, PathRoot, PropertyPathStability};
use super::{Checker, CheckerScope, DeclinedFlowNarrowing, Local, StablePathRead};

impl Checker<'_> {
    pub(super) fn nullable_receiver_call_span(&self, call: ExprId) -> Span {
        if let Expr::Call { callee, .. } = self.file.expr(call) {
            if let Some((_, span)) = self
                .file
                .non_adjacent_member_dot_spans
                .iter()
                .find(|(member, _)| *member == callee.0)
            {
                return *span;
            }
        }
        let name = self.call_callee_name_span(call);
        Span::new(name.lo.saturating_sub(1), name.lo)
    }

    pub(super) fn report_nullable_receiver_call(&mut self, call: ExprId, receiver: Ty) {
        self.report_nullable_receiver(self.nullable_receiver_call_span(call), receiver);
    }

    /// The facts recorded for the stable value at `path` that its being non-null (`non_null`) or
    /// null proves, each passing the stability gate at this proof.
    fn implied_null_check_facts(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        non_null: bool,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) {
        let Some(implications) = scope
            .value_implications(path)
            .filter(|implications| implications.question == ImplyingQuestion::NonNull)
        else {
            return;
        };
        for (implied, ty) in &implications.facts(non_null).narrowings {
            if self.is_proof_stable_or_decline(scope, implied, *ty, declined, site) {
                out.push((implied.clone(), *ty));
            }
        }
    }

    /// What proving the stable value at `path` null proves through its recorded implications
    /// (a `returns(null) implies …` effect of the call it holds).
    pub(super) fn implied_null_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) {
        self.implied_null_check_facts(scope, path, false, out, declined, site);
    }

    /// What proving the stable value at `path` non-null proves through its recorded
    /// implications: the receiver of a safe call the value holds, or a `returnsNotNull()`
    /// effect. A type test is that proof when its resolved target excludes null, and a
    /// non-null `as?` result is that proof even when the target bound admits null.
    pub(super) fn implied_non_null_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) {
        self.implied_null_check_facts(scope, path, true, out, declined, site);
    }

    /// Narrow what `path`'s implications prove on a branch that has already proven `path`
    /// non-null itself: the selector of a `?.` whose receiver is `path`.
    pub(super) fn apply_implied_non_null_narrowing(
        &mut self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        site: Span,
    ) {
        let mut implied = Vec::new();
        self.implied_null_check_facts(scope, path, true, &mut implied, &mut Vec::new(), site);
        self.apply_safe_selector_proofs(scope, implied);
    }

    /// Keep a subtype already proved for the path while adding a selector's non-null proof.
    fn apply_safe_selector_proofs(
        &mut self,
        scope: &CheckerScope<'_>,
        proofs: Vec<(NarrowPath, Ty)>,
    ) {
        for (path, ty) in proofs {
            let prior = self.current_path_proof(scope, &path);
            let refined = prior
                .filter(|prior| !prior.mentions_error() && !prior.mentions_pending())
                .map(|prior| {
                    if ty.upper_bound_admits_null() {
                        prior
                    } else {
                        prior.definitely_non_null()
                    }
                })
                .filter(|&prior| {
                    prior == ty
                        || (prior != Ty::Nothing
                            && crate::assignable::is_subtype(
                                &crate::assignable::TyCtx::new(),
                                self,
                                prior,
                                ty,
                            ))
                })
                .unwrap_or(ty);
            if prior != Some(refined) {
                self.apply_narrowing_unchecked(scope, &path, refined);
            }
        }
    }

    /// Apply the proofs made by entering a safe call's selector.
    pub(super) fn narrow_safe_call_selector(
        &mut self,
        scope: &CheckerScope<'_>,
        selector_scope: &CheckerScope<'_>,
        receiver: ExprId,
        safe_rt: Ty,
    ) {
        let stable_path = self.expr_access_path(receiver).filter(|path| {
            self.stable_path_ty(scope, path, self.span(receiver))
                .is_some()
        });
        let is_safe_chain = matches!(self.file.expr(receiver), Expr::SafeCall { .. });
        if stable_path.is_none() || is_safe_chain {
            // Reaching this selector proves every safe-call receiver in the chain non-null.
            let mut proven = Vec::new();
            let root =
                self.collect_non_null_narrowings(scope, receiver, &mut proven, &mut Vec::new());
            if let Some(root) = root {
                let site = self.span(receiver);
                if let Some(target) = self
                    .unstable_property_read_ty(scope, &root, site)
                    .and_then(proven_non_null)
                {
                    selector_scope.decline_property_cast(root, target);
                }
            }
            self.apply_safe_selector_proofs(selector_scope, proven);
        }
        if let Some(path) = stable_path {
            // Preserve the checked receiver type after the collector applies declared-type proofs.
            self.apply_narrowing_unchecked(selector_scope, &path, safe_rt);
            if !is_safe_chain {
                // A stored safe-call result can also imply that its original receiver is non-null.
                self.apply_implied_non_null_narrowing(selector_scope, &path, self.span(receiver));
            }
        }
    }

    /// The declared type of an unstable property read on a stable receiver.
    pub(super) fn unstable_property_read_ty(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        site: Span,
    ) -> Option<Ty> {
        let property = match path.segments.split_last() {
            Some((property, prefix)) => {
                let receiver = NarrowPath {
                    root: path.root.clone(),
                    segments: prefix.to_vec(),
                };
                StablePathRead::new(self).ty(scope, &receiver, site)?;
                property
            }
            None => match &path.root {
                PathRoot::TopLevel(property) => property,
                _ => return None,
            },
        };
        matches!(
            property.stability,
            PropertyPathStability::Mutable
                | PropertyPathStability::OpenOrCustomGetter
                | PropertyPathStability::Delegated
        )
        .then_some(property.ty)
    }

    /// Capture the selected property path after expression checking, once implicit and explicit
    /// receivers have both published their identities.
    pub(super) fn record_declined_property_read(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) {
        if !matches!(
            self.file.expr(expression),
            Expr::Name(_) | Expr::Member { .. }
        ) {
            return;
        }
        let Some(path) = self.expr_access_path(expression) else {
            return;
        };
        let property = path.segments.last().or(match &path.root {
            PathRoot::TopLevel(property) => Some(property),
            _ => None,
        });
        let Some(property) = property else { return };
        let span = self.span(expression);
        if let Some(target) = scope.declined_property_cast(&path) {
            self.declined_read_targets.insert(
                span,
                DeclinedRead {
                    name: property.name.clone(),
                    target,
                    property_stability: Some(property.stability),
                },
            );
        } else {
            self.declined_read_targets.remove(&span);
        }
    }

    /// Emit the failed proof only when its target would satisfy this use's requirement.
    pub(super) fn report_declined_read(&mut self, span: Span, expected: Ty, actual: Ty) -> bool {
        self.report_declined_read_when(span, |checker, read| {
            (read.property_stability.is_some() || actual.is_nullable() && !expected.is_nullable())
                && checker.receiver_is_assignable(
                    read.target,
                    checker.declared_function_semantic_type(expected),
                )
        })
    }

    pub(super) fn report_declined_member_read(
        &mut self,
        scope: &CheckerScope<'_>,
        receiver: Option<ExprId>,
        name: &str,
    ) -> bool {
        receiver.is_some_and(|receiver| {
            self.report_declined_property_receiver(receiver, |checker, target| {
                checker.member_read_exists_on_non_null(scope, target, name)
            })
        })
    }

    pub(super) fn report_declined_property_receiver(
        &mut self,
        receiver: ExprId,
        accepts: impl FnOnce(&Self, Ty) -> bool,
    ) -> bool {
        self.report_declined_read_when(self.span(receiver), |checker, read| {
            read.property_stability.is_some()
                && !read.target.upper_bound_admits_null()
                && accepts(checker, read.target)
        })
    }

    fn report_declined_read_when(
        &mut self,
        span: Span,
        accepts: impl FnOnce(&Self, &DeclinedRead) -> bool,
    ) -> bool {
        let Some(read) = self.declined_read_targets.get(&span) else {
            return false;
        };
        if !accepts(self, read) {
            return false;
        }
        let message = match read.property_stability {
            Some(PropertyPathStability::Mutable) => format!(
                "Smart cast to '{}' is impossible, because '{}' is a mutable property that could be mutated concurrently.",
                read.target.source_name(),
                read.name,
            ),
            Some(PropertyPathStability::OpenOrCustomGetter) => format!(
                "Smart cast to '{}' is impossible, because '{}' is a property that has an open or custom getter.",
                read.target.source_name(),
                read.name,
            ),
            Some(PropertyPathStability::Delegated) => format!(
                "Smart cast to '{}' is impossible, because '{}' is a delegated property.",
                read.target.source_name(),
                read.name,
            ),
            None => Self::declined_smartcast_message(&read.name, read.target),
            _ => return false,
        };
        if read.property_stability.is_some() {
            self.diags.report_error(
                span,
                crate::diag::NamedMessage {
                    subject: None,
                    name: crate::diag::names::SMARTCAST_IMPOSSIBLE,
                    message,
                },
            );
        } else {
            self.diags.error(span, message);
        }
        true
    }

    pub(super) fn null_proof_or_decline(
        &self,
        scope: &CheckerScope<'_>,
        path: &NarrowPath,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
        site: Span,
    ) {
        let stable = self.stable_path_ty(scope, path, site);
        match stable.and_then(proven_non_null) {
            Some(proven) => out.push((path.clone(), proven)),
            // A flexible value keeps its type under a null check. The proof is still recorded:
            // what a Java qualifier only reports about that value no longer applies.
            None if path.segments.is_empty() && stable.is_some_and(Ty::is_platform_nullable) => {
                out.extend(stable.map(|flexible| (path.clone(), flexible)));
            }
            None => {
                if let Some((name, mutated)) = self.closure_mutated_decline(scope, path, site) {
                    if let Some(proven) = proven_non_null(mutated) {
                        if self.closure_writes_conform(&name, site, proven) {
                            out.push((path.clone(), proven));
                        } else {
                            declined.push(DeclinedFlowNarrowing::CapturedLocal {
                                name,
                                target: proven,
                            });
                        }
                    }
                } else if let Some(proven) = self
                    .unstable_property_read_ty(scope, path, site)
                    .and_then(proven_non_null)
                {
                    declined.push(DeclinedFlowNarrowing::Property {
                        path: path.clone(),
                        target: proven,
                    });
                }
            }
        }
        self.implied_null_check_facts(scope, path, true, out, declined, site);
    }
}

/// A failed smart-cast proof attached to its checked read for assignment diagnostics.
pub(super) struct DeclinedRead {
    pub(super) name: String,
    pub(super) target: Ty,
    pub(super) property_stability: Option<PropertyPathStability>,
}

/// The type a value of type `ty` is proven to have once it is known not to be null: `T?` is `T`,
/// and a type parameter whose upper bound admits null (`V : S?`) is its definitely-non-null
/// `V & Any`. A type that already excludes null proves nothing new.
pub(super) fn proven_non_null(ty: Ty) -> Option<Ty> {
    match ty.kind() {
        // `T?` with a `T` that admits null is proven to be `T & Any`, not merely `T`.
        TyKind::Nullable(inner) => Some(proven_non_null(inner).unwrap_or(inner)),
        TyKind::TyParam(..) if ty.upper_bound_admits_null() => Some(ty.definitely_non_null()),
        _ => None,
    }
}

impl Local {
    pub(super) const fn has_unstable_delegated_read(self) -> bool {
        self.delegate_storage_ty.is_some()
    }
}
