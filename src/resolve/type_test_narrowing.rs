//! Smart casts proven by a successful type test: `value is T`, and a non-null `value as? T`.
//!
//! A safe cast is `null` exactly when its operand is not a `T`, so any proof that its result is
//! non-null (`!= null`, `?: return`, a completed safe call on it) proves `value is T` as well.

use super::*;

/// One type test whose success the caller has proven.
pub(super) struct TypeTest<'a> {
    /// The tested value.
    pub(super) operand: ExprId,
    /// The written target type.
    pub(super) ty: &'a TypeRef,
    /// Whether the proven test admits `null` (`is T?`).
    pub(super) nullable: bool,
    /// The source span of the proof, for the stability check.
    pub(super) site: Span,
}

impl Checker<'_> {
    /// Narrowings from a successful `test`: the operand's stable access path becomes the tested
    /// type. A proof denied by instability can still explain a SMARTCAST_IMPOSSIBLE diagnostic
    /// at a use that needs the tested type.
    pub(super) fn type_test_narrowings(
        &self,
        scope: &CheckerScope<'_>,
        test: TypeTest<'_>,
        out: &mut Vec<(NarrowPath, Ty)>,
        declined: &mut Vec<DeclinedFlowNarrowing>,
    ) {
        let TypeTest {
            operand,
            ty,
            nullable,
            site,
        } = test;
        let Some(path) = self.expr_access_path(operand) else {
            crate::trace_compiler!(
                "smartcast",
                "type test operand={} rejected: operand has no stable access path",
                operand.0,
            );
            return;
        };
        // The target is computed before the stability gate so a DECLINED proof can still name it.
        let stable_ty = self.stable_path_ty(scope, &path, site);
        // A successful test of an ordinary cast can prove the original operand non-null if
        // its read is stable. It proves no tested type about that operand, even for an unstable
        // local. A safe cast is different: its non-null result proves the tested type directly.
        if matches!(
            self.file.expr(operand),
            Expr::As {
                nullable: false,
                ..
            }
        ) {
            if !nullable {
                out.extend(
                    stable_ty
                        .and_then(super::safe_call_flow::proven_non_null)
                        .map(|narrowed| (path, narrowed)),
                );
            }
            return;
        }
        let tt = self
            .resolved_type_tys
            .get(&(ty.span.lo, ty.span.hi))
            .copied()
            .unwrap_or_else(|| self.type_ref_ty_silent(scope, ty));
        // Only a safe cast proves a non-null test against a nullable written type (`x as? T?`).
        let tt = if !nullable && ty.nullable() {
            tt.non_null()
        } else {
            tt
        };
        let mut narrowed = self.type_test_target(stable_ty, tt, nullable, ty.targs.is_empty());
        // Only stable values smart-cast soundly — a `var`/computed property could change. A local
        // only a capturing closure mutates stays stable for a target every such write conforms to.
        let closure_stable = stable_ty.is_none()
            && match self.closure_mutated_decline(scope, &path, site) {
                Some((name, declared)) => {
                    let target =
                        self.type_test_target(Some(declared), tt, nullable, ty.targs.is_empty());
                    match target {
                        Some(target) if self.closure_writes_conform(&name, site, target) => {
                            narrowed = Some(target);
                            true
                        }
                        _ => {
                            if let Some(narrowed) = narrowed {
                                declined.push(DeclinedFlowNarrowing::CapturedLocal {
                                    name,
                                    target: narrowed,
                                });
                            }
                            false
                        }
                    }
                }
                None => false,
            };
        if stable_ty.is_none() && !closure_stable {
            if let Some(declared) = self.unstable_property_read_ty(scope, &path, site) {
                if let Some(target) =
                    self.type_test_target(Some(declared), tt, nullable, ty.targs.is_empty())
                {
                    declined.push(DeclinedFlowNarrowing::Property {
                        path: path.clone(),
                        target,
                    });
                }
            }
            crate::trace_compiler!(
                "smartcast",
                "type test operand={} path={path:?} rejected: unstable",
                operand.0,
            );
            return;
        }
        if let Some(narrowed) = narrowed {
            crate::trace_compiler!(
                "smartcast",
                "type test operand={} path={path:?} target={narrowed:?}",
                operand.0,
            );
            // A stable local that holds the safe call carries the same non-null proof.
            // `val parent = anchor?.parent` then `parent is File` proves `anchor` non-null,
            // so a when guard `is File if anchor.prev is Table` can read `anchor.prev`.
            // The resolved target must exclude null, not merely lack a written `?`:
            // `null is T?` holds, and so does `null is T` when `T`'s upper bound admits null.
            let excludes_null = !nullable && !tt.admits_null() && !tt.upper_bound_admits_null();
            if excludes_null {
                self.implied_non_null_narrowings(scope, &path, out, declined, site);
            }
            out.push((path, narrowed));
            // A non-null type test can succeed on a safe-call chain only when every guarded
            // receiver was non-null. Publish those prefix facts as part of the same proof:
            // `holder?.value is String` permits an ordinary `holder.value` read in the guarded
            // branch. A target that admits null does not, because `null is T` can hold.
            if excludes_null && matches!(self.file.expr(operand), Expr::SafeCall { .. }) {
                self.null_check_narrowings(scope, operand, out, declined);
            }
        } else {
            crate::trace_compiler!(
                "smartcast",
                "type test operand={} path={path:?} rejected: target={tt:?}",
                operand.0,
            );
        }
    }

    /// The type test a non-null `value` proves when it is a safe cast `operand as? T`: the cast
    /// yields `null` for every operand that is not a `T`, including `null` itself, so the proof is
    /// the non-null test `operand is T` even when `T` is written nullable.
    pub(super) fn safe_cast_type_test(&self, value: ExprId) -> Option<TypeTest<'_>> {
        match self.file.expr(value) {
            Expr::As {
                operand,
                ty,
                nullable: true,
            } => Some(TypeTest {
                operand: *operand,
                ty,
                nullable: false,
                site: self.span(value),
            }),
            _ => None,
        }
    }
}

impl Checker<'_> {
    /// The declared constituent a type-test proof keeps beside the proven type, if any. This is
    /// the single comparability rule for every stable value, `this` included.
    ///
    /// kotlinc types a smart cast as the intersection of the declared type and the proof, then
    /// drops a constituent that is a supertype of another. So `is B` on a value declared `A`
    /// keeps `A & B` unless one is a subtype of the other: a type-parameter declaration `M : A`
    /// stays `M & B`, and `Source<T>` proven `IntBox : Source<Int>` stays `Source<T> & IntBox`
    /// (its `value` is both a `T` and an `Int`). A non-null proof strips the declaration's `?`;
    /// a nullable test (`is B?`) still admits null, so the declaration keeps it. `Nothing?` is
    /// the exact null branch, never widened by re-attaching the declared classifier.
    pub(super) fn declared_constituent_beside_proof(&self, declared: Ty, proof: Ty) -> Option<Ty> {
        if proof.non_null() == Ty::Nothing {
            return None;
        }
        // A proof that admits null, written `B?` or a type parameter bounded so, proves nothing
        // about nullability. Otherwise a type parameter with a nullable bound has no `?` to strip:
        // it is compared as written and kept as `T & Any`, so `x as Any` on a `T` keeps `T`.
        let (compared, kept) = if crate::assignable::can_be_null(self, proof) {
            (declared, declared)
        } else {
            (declared.non_null(), declared.definitely_non_null())
        };
        let context = crate::assignable::TyCtx::new();
        let comparable = crate::assignable::is_subtype(&context, self, compared, proof)
            || crate::assignable::is_subtype(&context, self, proof, compared);
        (!comparable).then_some(kept)
    }
}
