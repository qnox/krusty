//! kotlinc's `PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION`.
//!
//! A private inline function is inlined into each inline function that calls it. When that caller
//! is not private, its published body then holds whatever private classes the private body uses,
//! so the call is reported. Both functions are in one file, and the caller may be checked first,
//! so the calls are judged once the whole file is checked.

use super::*;

#[derive(Default)]
pub(super) struct PrivateInlineExposure {
    /// Private inline bodies being checked, innermost last.
    open: Vec<crate::fir::DeclarationId>,
    reaches: HashMap<crate::fir::DeclarationId, Reach>,
    /// Calls written in a non-private inline body, with the declaration each selected.
    published_calls: Vec<(ExprId, crate::fir::DeclarationId)>,
}

/// What one private inline body uses itself.
#[derive(Default)]
struct Reach {
    private_class: Option<TypeName>,
    calls: Vec<crate::fir::DeclarationId>,
}

impl PrivateInlineExposure {
    /// The first private class `function`'s body uses, its private inline callees' included.
    fn private_class_reached(&self, function: crate::fir::DeclarationId) -> Option<TypeName> {
        let mut pending = vec![function];
        let mut seen = HashSet::default();
        while let Some(next) = pending.pop() {
            if !seen.insert(next) {
                continue;
            }
            let Some(reach) = self.reaches.get(&next) else {
                continue;
            };
            if reach.private_class.is_some() {
                return reach.private_class;
            }
            pending.extend(reach.calls.iter().rev());
        }
        None
    }
}

impl Checker<'_> {
    /// Start recording what `function` uses, when it is a private inline function.
    pub(super) fn enter_private_inline_body(
        &mut self,
        function: &FunDecl,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> bool {
        let Some(declaration) = declaration
            .filter(|_| function.is_inline() && function.visibility == Visibility::Private)
        else {
            return false;
        };
        let exposure = &mut self.inline_access.exposure;
        exposure.reaches.entry(declaration).or_default();
        exposure.open.push(declaration);
        true
    }

    pub(super) fn leave_private_inline_body(&mut self, entered: bool) {
        if entered {
            self.inline_access.exposure.open.pop();
        }
    }

    /// A type the body being checked uses: a value's type, a written type, or a parameter of a
    /// selected callee.
    pub(super) fn note_private_inline_use(&mut self, types: &[Ty]) {
        let Some(&open) = self.inline_access.exposure.open.last() else {
            return;
        };
        if self.inline_access.exposure.reaches[&open]
            .private_class
            .is_some()
        {
            return;
        }
        let found = std::cell::Cell::new(None);
        for ty in types {
            ty.mentions_marker(&|part| {
                let private = part
                    .obj_internal()
                    .filter(|class| self.is_effectively_private_class(*class));
                found.set(found.get().or(private));
                private.is_some()
            });
        }
        if let Some(reach) = self.inline_access.exposure.reaches.get_mut(&open) {
            reach.private_class = found.get();
        }
    }

    pub(super) fn note_private_inline_call(
        &mut self,
        call: ExprId,
        callee: Option<crate::fir::DeclarationId>,
        parameters: &[Ty],
    ) {
        self.note_private_inline_use(parameters);
        let Some(callee) = callee else {
            return;
        };
        let published = self.in_non_private_inline();
        let exposure = &mut self.inline_access.exposure;
        if let Some(reach) = exposure
            .open
            .last()
            .and_then(|open| exposure.reaches.get_mut(open))
        {
            reach.calls.push(callee);
        } else if published {
            exposure.published_calls.push((call, callee));
        }
    }

    /// Private, or declared inside a private class.
    fn is_effectively_private_class(&self, class: TypeName) -> bool {
        std::iter::successors(Some(class), |class| class.nested_owner()).any(|class| {
            !self.exact_anonymous_class_roots.contains(&class)
                && self.resolver().classifier(class).is_some_and(|class| {
                    class.access == crate::libraries::ClassifierAccess::Private
                })
        })
    }

    pub(super) fn report_private_types_exposed_by_inline(&mut self) {
        let mut reported = HashSet::default();
        let calls = std::mem::take(&mut self.inline_access.exposure.published_calls);
        for (call, callee) in calls {
            let Some(class) = self.inline_access.exposure.private_class_reached(callee) else {
                continue;
            };
            // Inference may check one call more than once.
            if !reported.insert(call) {
                continue;
            }
            let message = format!(
                "non-private inline function accesses a private class '{}'.",
                class.segment_ref()
            );
            let language = &self.file.language;
            let warning = language
                .private_type_exposed_by_inline_warning_format
                .as_ref()
                .map(|format| format.message(&message));
            let forbidden = language.forbid_private_type_exposed_by_inline;
            self.report_deprecation_error(
                self.call_callee_name_span(call),
                forbidden,
                warning.as_deref(),
                DeprecationNames {
                    error: crate::diag::names::PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_ERROR,
                    warning:
                        crate::diag::names::PRIVATE_TYPE_USED_IN_NON_PRIVATE_INLINE_FUNCTION_WARNING,
                },
                &message,
            );
        }
    }
}
