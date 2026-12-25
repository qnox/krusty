//! The function shape a lexical value offers to a call written with its name.

use super::*;

impl Checker<'_> {
    /// Semantic function shape of a lexical value. An explicit/adapted function type belongs to the
    /// binding and wins over the raw callable-reference signature retained behind a reflection type.
    pub(super) fn local_callable_type(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Option<(Ty, ReceiverFnValueOrigin)> {
        // A binding that cannot be called (`val designer = Designer()`) does not hide an outer
        // one that can (the parameter `designer: Designer.() -> Unit`): call resolution tries the
        // next scope level when this level has no invokable candidate.
        let mut nearest = true;
        for rung in scope.ancestors() {
            let Some(local) = rung
                .own_binding(name, Ns::Value)
                .and_then(|binding| binding.value())
            else {
                continue;
            };
            // Flow narrowing is a fact about the binding a read of `name` selects.
            let nominal = if std::mem::take(&mut nearest) {
                self.local_narrowing(scope, name).unwrap_or(local.ty)
            } else {
                local.ty
            };
            let semantic = nominal
                .is_fun()
                .then_some(nominal)
                .or(local.callable_reference_type)
                .or_else(|| {
                    crate::symbol_resolver::classifier_callable_signature(
                        &self.fed_source(),
                        nominal,
                    )
                });
            let Some(semantic) = semantic else {
                continue;
            };
            crate::trace_compiler!(
                "resolve",
                "callable value name={name} nominal={nominal:?} semantic={semantic:?} origin={:?}",
                local.origin,
            );
            return Some((semantic, local.origin));
        }
        None
    }
}
