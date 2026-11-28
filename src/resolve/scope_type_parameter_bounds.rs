//! The bounds an in-scope type parameter declares beyond its first.

use crate::types::{Ty, TyKind};

use super::{CheckerScope, Ns, ScopeBinding};

impl CheckerScope<'_> {
    /// Bounds beyond the first for whichever in-scope parameter has `bound` as its first. A type
    /// parameter reaches the body already erased to its first bound, so that erasure — not the
    /// parameter's name — is what a member lookup has in hand; this maps back from it.
    pub(super) fn tparam_extra_bounds(&self, bound: Ty) -> Vec<Ty> {
        if let TyKind::TyParam(identity, _) | TyKind::Var(identity, _) = bound.non_null().kind() {
            for rung in self.classifier_rungs() {
                let mut matched = None;
                rung.own_bindings(Ns::Classifier, |_, binding| {
                    if let ScopeBinding::TypeParam {
                        bound,
                        extra_bounds,
                        ..
                    } = binding
                    {
                        if bound.non_null().ty_param_name() == Some(identity.as_str()) {
                            matched = Some(extra_bounds.clone());
                        }
                    }
                });
                if let Some(bounds) = matched {
                    return bounds;
                }
            }
            return Vec::new();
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
