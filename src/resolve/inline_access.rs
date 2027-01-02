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
    /// How many `inline` functions or accessors of any visibility are being checked.
    inline_body_depth: u32,
    /// `this_labels.len()` at the entry of each effectively public-API inline body. A `super`
    /// whose receiver rung lies below the innermost entry belongs to a class that encloses the
    /// inline function, so the published body would reach that class's super member from outside.
    effective_public_api_label_depths: Vec<usize>,
    /// `super` qualifiers already reported for the public-API super rule.
    reported_super_qualifiers: HashSet<ExprId>,
    /// Calls already reported for the public-API access rule.
    reported_public_api_calls: HashSet<ExprId>,
    /// What private inline bodies reach, and the calls that publish them.
    pub(super) exposure: super::private_inline_exposure::PrivateInlineExposure,
    /// Inline-parameter reads already reported as illegal usages.
    reported_parameter_usages: HashSet<ExprId>,
    reported_context_parameters: HashSet<u32>,
    /// Enclosing inline body depths set aside while checking a nested or anonymous class body.
    saved_class_body_depths: Vec<SavedClassBodyDepths>,
}

struct SavedClassBodyDepths {
    non_private_inline_depth: u32,
    suspended_inline_body_depth: Option<u32>,
}

/// Depth flags pushed when checking an `inline` function or accessor body.
#[derive(Clone, Copy, Default)]
pub(super) struct InlineBodyFrame {
    public_api_access: bool,
    effective_public_api: bool,
    non_private_inline: bool,
    inline_body: bool,
}

impl InlineAccessState {
    /// Whether the illegal usage `read` of an inline parameter is reported for the first time.
    pub(super) fn first_parameter_usage_report(&mut self, read: ExprId) -> bool {
        self.reported_parameter_usages.insert(read)
    }

    /// Whether the inlined context parameter written at `start` is reported for the first time.
    pub(super) fn first_context_parameter_report(&mut self, start: u32) -> bool {
        self.reported_context_parameters.insert(start)
    }

    /// Save and reset `non_private_inline_depth` when entering a nested/anonymous class body.
    /// That class's own non-inline constructors and methods are compiled into the class itself
    /// (so direct field loads of its own properties are valid), while `public_api_depth` and
    /// `effective_public_api_depth` intentionally remain active because `kotlinc` still hides
    /// explicit backing-field types and rejects non-public-API calls inside them. When entering
    /// an anonymous object's body, also set aside `inline_body_depth`, because kotlinc does not
    /// treat an anonymous object's body as part of the enclosing `inline` body.
    pub(super) fn suspend_for_class_body(&mut self, anonymous_object: bool) {
        let saved = SavedClassBodyDepths {
            non_private_inline_depth: std::mem::replace(&mut self.non_private_inline_depth, 0),
            suspended_inline_body_depth: anonymous_object
                .then(|| std::mem::take(&mut self.inline_body_depth)),
        };
        self.saved_class_body_depths.push(saved);
    }

    pub(super) fn restore_class_body(&mut self) {
        let saved = self
            .saved_class_body_depths
            .pop()
            .expect("balanced class body inline-depth save/restore");
        self.non_private_inline_depth = saved.non_private_inline_depth;
        if let Some(depth) = saved.suspended_inline_body_depth {
            self.inline_body_depth = depth;
        }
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
            if self.is_enum_entry_class(class.stable_declaration) {
                return false;
            }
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

    /// Whether the class whose body is being checked is public API: not anonymous, not an enum
    /// entry body, and not private or package-private.
    fn innermost_class_is_public_api(&self) -> bool {
        let Some(internal) = self
            .this_labels
            .iter()
            .rev()
            .find(|(_, _, is_class, _)| *is_class)
            .and_then(|(_, ty, _, _)| ty.obj_internal())
        else {
            return false;
        };
        if self.exact_anonymous_class_roots.contains(&internal) {
            return false;
        }
        let Some(class) = self.resolver().classifier(internal) else {
            return false;
        };
        if self.is_enum_entry_class(class.stable_declaration) {
            return false;
        }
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
    }

    /// An enum entry body is an anonymous class, though it is declared under the entry's name.
    fn is_enum_entry_class(&self, declaration: Option<crate::fir::DeclarationId>) -> bool {
        declaration
            .and_then(|declaration| self.resolved_index?.declaration_header(declaration))
            .is_some_and(|header| {
                header
                    .flags
                    .has(crate::fir::DeclarationFlags::ENUM_ENTRY_CLASS)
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
        self.inline_access.inline_body_depth += 1;
        if public_api_access {
            self.inline_access.public_api_depth += 1;
        }
        if effective_public_api {
            self.inline_access.effective_public_api_depth += 1;
            // The enclosing chain excludes the class the body is declared in, so its own
            // publicity is judged here: a body inside an anonymous object or enum entry body is
            // never published. Depth 0 matches no receiver rung.
            let labels = if self.innermost_class_is_public_api() {
                self.this_labels.len()
            } else {
                0
            };
            self.inline_access
                .effective_public_api_label_depths
                .push(labels);
        }
        if non_private_inline {
            self.inline_access.non_private_inline_depth += 1;
        }
        InlineBodyFrame {
            public_api_access,
            effective_public_api,
            non_private_inline,
            inline_body: true,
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
        let frame = self.enter_inline_body_with(true, property.visibility, &annotations);
        self.note_published_inline_body(&frame, property.span);
        frame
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
        let frame = self.enter_inline_body_with(true, visibility, &annotations);
        self.note_published_inline_body(&frame, property.span);
        frame
    }

    pub(super) fn note_published_inline_body(&mut self, frame: &InlineBodyFrame, body: Span) {
        if frame.non_private_inline {
            self.inline_access
                .exposure
                .note_published_body(body, &self.active_lexical_policies);
        }
    }

    pub(super) fn leave_inline_body(&mut self, frame: InlineBodyFrame) {
        if frame.inline_body {
            self.inline_access.inline_body_depth -= 1;
        }
        if frame.public_api_access {
            self.inline_access.public_api_depth -= 1;
        }
        if frame.effective_public_api {
            self.inline_access.effective_public_api_depth -= 1;
            self.inline_access.effective_public_api_label_depths.pop();
        }
        if frame.non_private_inline {
            self.inline_access.non_private_inline_depth -= 1;
        }
    }

    /// Whether the body being checked is inside an `inline` function or accessor of any visibility.
    pub(super) fn in_inline_body(&self) -> bool {
        self.inline_access.inline_body_depth != 0
    }

    /// kotlinc does not yet support a function declared inside an `inline` body. The report spans
    /// the `fun` keyword, which starts the declaration's span.
    pub(super) fn reject_local_function_in_inline_body(&mut self, function: &FunDecl) {
        if !self.in_inline_body()
            || self.suppresses_diagnostic(crate::diag::names::NOT_YET_SUPPORTED_IN_INLINE.as_str())
        {
            return;
        }
        let keyword = Span {
            lo: function.span.lo,
            hi: function.span.lo + "fun".len() as u32,
        };
        self.diags.report_error(
            keyword,
            crate::diagnostic_wording::local_function_in_inline(),
        );
    }

    /// kotlinc does not yet support a class declared inside an `inline` body, nor the member
    /// functions of that class. Like kotlinc's `CLASS_KEYWORD` locator, a `class` spans its
    /// `class` keyword while an `interface` (no `class` keyword) spans the whole declaration; each
    /// member function is reported like a local function.
    pub(super) fn reject_local_class_in_inline_body(&mut self, class: &ClassDecl) {
        if !self.in_inline_body()
            || class.is_singleton()
            || self.suppresses_diagnostic(crate::diag::names::NOT_YET_SUPPORTED_IN_INLINE.as_str())
        {
            return;
        }
        let span = match class.kind {
            ClassKind::Class => Span {
                lo: class.span.lo,
                hi: class.span.lo + "class".len() as u32,
            },
            ClassKind::Interface => class.span,
            ClassKind::Enum | ClassKind::Annotation => return,
        };
        self.diags
            .report_error(span, crate::diagnostic_wording::local_class_in_inline());
        for method in &class.methods {
            self.reject_local_function_in_inline_body(method);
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

    /// A `super` member access in an effectively public-API `inline` function whose receiver is a
    /// class enclosing that function. The published body reaches the super member from the call
    /// site, where only a synthetic accessor could do it, so kotlinc reports the qualifier.
    pub(super) fn report_super_from_public_inline(
        &mut self,
        qualifier: ExprId,
        receiver_rung: usize,
    ) {
        let Some(&entry) = self.inline_access.effective_public_api_label_depths.last() else {
            return;
        };
        if receiver_rung >= entry
            || !self
                .inline_access
                .reported_super_qualifiers
                .insert(qualifier)
        {
            return;
        }
        let diagnostic = crate::diag::names::SUPER_CALL_FROM_PUBLIC_INLINE;
        if self.suppresses_diagnostic(diagnostic.as_str()) {
            return;
        }
        self.diags.error_named(
            self.span(qualifier),
            diagnostic,
            "accessing super members from public-API inline function is deprecated.",
        );
    }
}
