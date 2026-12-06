//! The bounds an in-scope type parameter declares beyond its first.

use crate::types::{Ty, TyKind, TyParamName};

use super::{CheckerScope, Ns, ScopeBinding};

impl CheckerScope<'_> {
    /// Read facts about a resolved formal without looking its source spelling up again.
    pub(super) fn map_tparam_identity<T>(
        &self,
        identity: TyParamName,
        read: impl Fn(Ty, &[Ty], bool) -> T,
    ) -> Option<T> {
        for rung in self.classifier_rungs() {
            let mut matched = None;
            rung.own_bindings(Ns::Classifier, |_, binding| {
                let ScopeBinding::TypeParam {
                    bound,
                    extra_bounds,
                    reified,
                } = binding
                else {
                    return;
                };
                if matches!(
                    bound.non_null().kind(),
                    TyKind::TyParam(found, _) | TyKind::Var(found, _) if found == identity
                ) {
                    matched = Some(read(*bound, extra_bounds, *reified));
                }
            });
            if matched.is_some() {
                return matched;
            }
        }
        None
    }

    /// Bounds beyond the first for whichever in-scope parameter has `bound` as its first. A type
    /// parameter reaches the body already erased to its first bound, so that erasure — not the
    /// parameter's name — is what a member lookup has in hand; this maps back from it.
    pub(super) fn tparam_extra_bounds(&self, bound: Ty) -> Vec<Ty> {
        if let TyKind::TyParam(identity, _) | TyKind::Var(identity, _) = bound.non_null().kind() {
            return self
                .map_tparam_identity(identity, |_, bounds, _| bounds.to_vec())
                .unwrap_or_default();
        }
        let Some(want) = bound.obj_internal() else {
            return Vec::new();
        };
        self.classifier_rungs()
            .map(|rung| {
                let mut out = Vec::new();
                rung.own_bindings(Ns::Classifier, |_, binding| {
                    if let ScopeBinding::TypeParam {
                        bound,
                        extra_bounds,
                        ..
                    } = binding
                    {
                        if bound.obj_internal() == Some(want) {
                            out.extend(extra_bounds.iter().copied());
                        }
                    }
                });
                out
            })
            .find(|bounds: &Vec<Ty>| !bounds.is_empty())
            .unwrap_or_default()
    }
}
