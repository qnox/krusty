//! Public-API inline access diagnostics.
//!
//! The checker consumes resolved declaration visibility and annotation identities. JVM accessor
//! representation is a backend concern and does not participate in this decision.

use super::*;

/// What the `inline` function rules track while bodies are checked. Inference may check one
/// call or body more than once, so each rule reports an expression once.
#[derive(Default)]
pub(super) struct InlineAccessState {
    /// How many public or protected `inline` functions are being checked. A call to a
    /// non-public-API function inside one is rejected. An `internal` or `private` inline body is
    /// not this boundary.
    public_api_depth: u32,
    /// How many effectively public-API inline functions or accessors are active, considering
    /// enclosing classifier visibility and `@PublishedApi`.
    effective_public_api_depth: u32,
    /// How many non-private inline functions or accessors are active (bodies whose call sites may
    /// inline outside the declaring class).
    non_private_inline_depth: u32,
    /// For each active effectively public-API inline body, how many receiver labels were in scope
    /// when it was entered. A `super` that resolves to a label below that count belongs to a class
    /// the body is a member of (or nested in); one at or above it belongs to a class the body
    /// itself declares.
    effective_public_api_receiver_floors: Vec<usize>,
    /// Calls already reported for the public-API access rule.
    reported_public_api_calls: HashSet<ExprId>,
    /// `super` qualifiers already reported as called from a public-API inline body.
    reported_super_calls: HashSet<ExprId>,
    /// Inline-parameter reads already reported as illegal usages.
    reported_parameter_usages: HashSet<ExprId>,
}

/// Depth flags pushed when checking an `inline` function or accessor body.
#[derive(Clone, Copy, Default)]
pub(super) struct InlineBodyFrame {
    public_api_access: bool,
    effective_public_api: bool,
    non_private_inline: bool,
    /// Whether this body published its `super` qualifiers (see `report_super_call_from_public_inline`).
    publishes_super_calls: bool,
}

impl InlineAccessState {
    /// Whether the illegal usage `read` of an inline parameter is reported for the first time.
    pub(super) fn first_parameter_usage_report(&mut self, read: ExprId) -> bool {
        self.reported_parameter_usages.insert(read)
    }

    /// Save and reset `non_private_inline_depth` when entering a nested/anonymous class body.
    /// That class's own non-inline constructors and methods are compiled into the class itself
    /// (so direct field loads of its own properties are valid), while `public_api_depth` and
    /// `effective_public_api_depth` intentionally remain active because `kotlinc` still hides
    /// explicit backing-field types and rejects non-public-API calls inside them.
    pub(super) fn take_non_private_inline_depth(&mut self) -> u32 {
        std::mem::replace(&mut self.non_private_inline_depth, 0)
    }

    pub(super) fn restore_non_private_inline_depth(&mut self, depth: u32) {
        self.non_private_inline_depth = depth;
    }
}

impl Checker<'_> {
    /// Public or protected visibility, or `@PublishedApi` on an `internal` declaration. The
    /// annotation is the resolved classifier identity already stored on the candidate, never the
    /// source spelling.
    pub(super) fn is_public_api_for_inline_access(
        visibility: Visibility,
        annotations: &[TypeName],
    ) -> bool {
        visibility.is_public_api()
            || annotations
                .iter()
                .any(|annotation| *annotation == crate::types::wk::published_api())
    }

    fn enclosing_classes_are_public_api(&self) -> bool {
        self.lexical_class_context.iter().copied().all(|enclosing| {
            let Some(class) = self.resolver().classifier(enclosing) else {
                return false;
            };
            match class.access {
                crate::libraries::ClassifierAccess::Public
                | crate::libraries::ClassifierAccess::Protected => true,
                crate::libraries::ClassifierAccess::Internal => class
                    .annotations
                    .iter()
                    .any(|annotation| annotation.annotation == crate::types::wk::published_api()),
                crate::libraries::ClassifierAccess::Private
                | crate::libraries::ClassifierAccess::PackagePrivate => false,
            }
        })
    }

    fn enter_inline_body_with(
        &mut self,
        is_inline: bool,
        visibility: Visibility,
        annotations: &[TypeName],
    ) -> InlineBodyFrame {
        if !is_inline {
            return InlineBodyFrame::default();
        }
        let public_api_access = Self::is_public_api_for_inline_access(visibility, annotations);
        let effective_public_api = public_api_access && self.enclosing_classes_are_public_api();
        let non_private_inline = visibility != Visibility::Private;
        if public_api_access {
            self.inline_access.public_api_depth += 1;
        }
        // An enum entry body is an anonymous subclass, which is no public API: its `super` stays.
        let publishes_super_calls = effective_public_api
            && !self
                .this_labels
                .last()
                .is_some_and(|&(_, ty, is_class, _)| {
                    !is_class && self.enum_entry_supertype(ty).is_some()
                });
        if effective_public_api {
            self.inline_access.effective_public_api_depth += 1;
        }
        if publishes_super_calls {
            let floor = self.this_labels.len();
            self.inline_access
                .effective_public_api_receiver_floors
                .push(floor);
        }
        if non_private_inline {
            self.inline_access.non_private_inline_depth += 1;
        }
        InlineBodyFrame {
            public_api_access,
            effective_public_api,
            non_private_inline,
            publishes_super_calls,
        }
    }

    pub(super) fn enter_inline_function(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &FunDecl,
    ) -> InlineBodyFrame {
        if !function.is_inline() {
            return InlineBodyFrame::default();
        }
        let annotations = function
            .annotations
            .iter()
            .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
            .collect::<Vec<_>>();
        self.enter_inline_body_with(true, function.visibility, &annotations)
    }

    pub(super) fn enter_inline_getter(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
    ) -> InlineBodyFrame {
        if !property.getter_inline {
            return InlineBodyFrame::default();
        }
        let annotations = property
            .annotations
            .iter()
            .chain(
                property
                    .getter_annotations
                    .iter()
                    .map(|entry| &entry.annotation),
            )
            .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
            .collect::<Vec<_>>();
        self.enter_inline_body_with(true, property.visibility, &annotations)
    }

    pub(super) fn enter_inline_setter(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        setter: &PropAccessor,
    ) -> InlineBodyFrame {
        if !setter.is_inline {
            return InlineBodyFrame::default();
        }
        let annotations = property
            .annotations
            .iter()
            .chain(setter.annotations.iter().map(|entry| &entry.annotation))
            .filter_map(|annotation| self.annotation_identity_in_scope(scope, annotation))
            .collect::<Vec<_>>();
        let visibility = setter.visibility.unwrap_or(property.visibility);
        self.enter_inline_body_with(true, visibility, &annotations)
    }

    pub(super) fn leave_inline_body(&mut self, frame: InlineBodyFrame) {
        if frame.public_api_access {
            self.inline_access.public_api_depth -= 1;
        }
        if frame.effective_public_api {
            self.inline_access.effective_public_api_depth -= 1;
        }
        if frame.publishes_super_calls {
            self.inline_access
                .effective_public_api_receiver_floors
                .pop();
        }
        if frame.non_private_inline {
            self.inline_access.non_private_inline_depth -= 1;
        }
    }

    pub(super) fn in_effective_public_api_inline(&self) -> bool {
        self.inline_access.effective_public_api_depth > 0
    }

    pub(super) fn in_non_private_inline(&self) -> bool {
        self.inline_access.non_private_inline_depth > 0
    }

    /// A public-API `inline` function publishes its body into every caller. A non-public-API
    /// callee is rejected at the reference. `@PublishedApi internal` is public API for this
    /// check. An inline callee names the transitive form, because its own body would be
    /// published too.
    pub(super) fn reject_non_public_api_from_public_inline(
        &mut self,
        call: ExprId,
        callee_is_public_api: bool,
        inline: InlineKind,
    ) {
        if self.inline_access.public_api_depth == 0 || callee_is_public_api {
            return;
        }
        if !self.inline_access.reported_public_api_calls.insert(call) {
            return;
        }
        let message = if inline.can_inline() {
            "public-API inline function cannot access non-public-API inline function as it could transitively access non-public-API declarations."
        } else {
            "public-API inline function cannot access non-public-API function."
        };
        self.diags
            .error(self.call_callee_name_span(call), message.to_string());
    }

    /// A `super` qualifier written in the body of an effectively public-API `inline` function (or
    /// a lambda or anonymous object inside it) publishes a non-virtual call into every caller, so
    /// kotlinc reports it. A `super` that resolves to a class the body declares itself is not
    /// part of the published body.
    pub(super) fn report_super_call_from_public_inline(
        &mut self,
        super_qualifier: ExprId,
        receiver: &ImplicitReceiver,
    ) {
        let Some(&floor) = self
            .inline_access
            .effective_public_api_receiver_floors
            .first()
        else {
            return;
        };
        let resolved = self
            .this_labels
            .len()
            .checked_sub(1 + receiver.receiver_depth);
        if !resolved.is_some_and(|index| index < floor)
            || !self
                .inline_access
                .reported_super_calls
                .insert(super_qualifier)
        {
            return;
        }
        let diagnostic = crate::diag::names::SUPER_CALL_FROM_PUBLIC_INLINE;
        if self.suppresses_diagnostic(diagnostic.as_str()) {
            return;
        }
        self.diags.error_named(
            self.span(super_qualifier),
            diagnostic,
            "accessing super members from public-API inline function is deprecated.",
        );
    }
}
