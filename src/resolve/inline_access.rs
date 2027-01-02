//! Public-API inline access diagnostics.
//!
//! The checker consumes resolved declaration visibility and annotation identities. JVM accessor
//! representation is a backend concern and does not participate in this decision.

use super::upper_bound_violations::typealias_exposure::EffectiveVisibility;
use super::*;

/// What the `inline` function rules track while bodies are checked. Inference may check one
/// call or body more than once, so each rule reports an expression once.
#[derive(Default)]
pub(super) struct InlineAccessState {
    /// How many effectively public-API inline functions or accessors are active, considering
    /// enclosing classifier visibility and `@PublishedApi`. A call to a non-public-API function
    /// inside one is rejected; an `internal` or `private` inline body, or a public one inside a
    /// non-public class, is not this boundary.
    effective_public_api_depth: u32,
    /// How many non-private inline functions or accessors are active (bodies whose call sites may
    /// inline outside the declaring class).
    non_private_inline_depth: u32,
    /// How many `inline` functions or accessors of any visibility are being checked.
    inline_body_depth: u32,
    /// Effective visibility of each active `inline` body (`None` for Java package-private).
    active_inline_visibilities: Vec<Option<EffectiveVisibility>>,
    /// `this_labels.len()` at the entry of each effectively public-API inline body. A `super`
    /// whose receiver rung lies below the innermost entry belongs to a class that encloses the
    /// inline function, so the published body would reach that class's super member from outside.
    effective_public_api_label_depths: Vec<usize>,
    /// `super` qualifiers already reported for the public-API super rule.
    reported_super_qualifiers: HashSet<ExprId>,
    /// Calls already reported for the public-API access rule.
    reported_public_api_calls: HashSet<ExprId>,
    /// Calls already reported for `LESS_VISIBLE_TYPE_IN_INLINE_ACCESSED_SIGNATURE_ERROR`.
    reported_less_visible_inline_calls: HashSet<ExprId>,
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
    /// (so direct field loads of its own properties are valid), while
    /// `effective_public_api_depth` intentionally remains active because `kotlinc` still hides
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

    fn classifier_is_public_api_shape(&self, class: &crate::libraries::LibraryType) -> bool {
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

    fn enclosing_classes_are_public_api(&self) -> bool {
        self.lexical_class_context.iter().copied().all(|enclosing| {
            self.resolver()
                .classifier(enclosing)
                .is_some_and(|class| self.classifier_is_public_api_shape(&class))
        })
    }

    /// Whether `classifier` is a local class or anonymous object (Kotlin's `Local` visibility).
    /// Its members and constructors belong to the enclosing body rather than an external
    /// non-public-API declaration, so kotlinc skips both `NON_PUBLIC_CALL_FROM_PUBLIC_INLINE`
    /// and `LESS_VISIBLE_TYPE_IN_INLINE_ACCESSED_SIGNATURE_ERROR` for calls targeting it.
    fn classifier_is_local(&self, classifier: TypeName) -> bool {
        if self.exact_anonymous_class_roots.contains(&classifier)
            || self
                .checked_local_classifier_identities
                .values()
                .any(|&local| local == classifier)
        {
            return true;
        }
        let declaration = self
            .resolved_index
            .and_then(|index| index.classifier_declaration(classifier))
            .or_else(|| {
                self.resolver()
                    .classifier(classifier)
                    .and_then(|class| class.stable_declaration)
            });
        declaration
            .and_then(|id| self.resolved_index?.declaration_header(id))
            .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS))
    }

    /// Whether `classifier` and all of its enclosing classifiers are public API.
    pub(super) fn classifier_is_public_api(&self, classifier: TypeName) -> bool {
        let mut current = Some(classifier);
        while let Some(internal) = current {
            if self.exact_anonymous_class_roots.contains(&internal) {
                return false;
            }
            let Some(class) = self.resolver().classifier(internal) else {
                break;
            };
            if !self.classifier_is_public_api_shape(&class) {
                return false;
            }
            current = Self::declaring_classifier(class.declaration_name.as_ref());
        }
        true
    }

    /// Effective visibility of the inline declaration currently being entered.
    fn inline_effective_visibility(
        &self,
        visibility: Visibility,
        annotations: &[TypeName],
    ) -> Option<EffectiveVisibility> {
        if self
            .this_labels
            .last()
            .is_some_and(|(_, ty, _, _)| self.enum_entry_supertype(*ty).is_some())
        {
            return Some(EffectiveVisibility::PrivateInClass);
        }
        let container = self.lexical_class_context.first().copied();
        if container.is_some_and(|internal| self.exact_anonymous_class_roots.contains(&internal)) {
            return Some(EffectiveVisibility::PrivateInClass);
        }
        let access = if visibility == Visibility::Internal
            && annotations
                .iter()
                .any(|annotation| *annotation == crate::types::wk::published_api())
        {
            crate::libraries::ClassifierAccess::Public
        } else {
            match visibility {
                Visibility::Public => crate::libraries::ClassifierAccess::Public,
                Visibility::Internal => crate::libraries::ClassifierAccess::Internal,
                Visibility::Protected => crate::libraries::ClassifierAccess::Protected,
                Visibility::Private => crate::libraries::ClassifierAccess::Private,
                Visibility::PackagePrivate => return None,
            }
        };
        let declared = Self::declared_visibility(access, container)?;
        match container {
            Some(enclosing) => {
                let (enclosing_vis, _) = self.classifier_effective_visibility(enclosing)?;
                Some(enclosing_vis.narrowed_by(declared, &|a, b| self.obj_name_is_subtype(a, b)))
            }
            None => Some(declared),
        }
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
        self.resolver()
            .classifier(internal)
            .is_some_and(|class| self.classifier_is_public_api_shape(&class))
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
        let effective_visibility = self.inline_effective_visibility(visibility, annotations);
        self.inline_access.inline_body_depth += 1;
        self.inline_access
            .active_inline_visibilities
            .push(effective_visibility);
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
            self.inline_access.active_inline_visibilities.pop();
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
}

pub(super) enum InlineCalleeKind {
    Function(InlineKind),
    Constructor,
}

impl Checker<'_> {
    /// Whether an inline call's owner and declaration access permit calling it inside an
    /// active public-API inline body; emits `NON_PUBLIC_CALL_FROM_PUBLIC_INLINE` (or the
    /// transitive inline variant) when rejected.
    pub(super) fn reject_non_public_api_from_public_inline(
        &mut self,
        call: ExprId,
        callee_is_public_api: bool,
        kind: InlineCalleeKind,
    ) -> bool {
        if self.inline_access.effective_public_api_depth == 0 || callee_is_public_api {
            return false;
        }
        if self.inline_access.reported_public_api_calls.insert(call) {
            let (diagnostic, message) = match kind {
                InlineCalleeKind::Constructor => (
                    crate::diag::names::NON_PUBLIC_CALL_FROM_PUBLIC_INLINE,
                    "Public-API inline function cannot access non-public-API constructor.",
                ),
                InlineCalleeKind::Function(inline) if inline.can_inline() => (
                    crate::diag::names::NON_PUBLIC_INLINE_CALL_FROM_PUBLIC_INLINE,
                    "Public-API inline function cannot access non-public-API inline function as it could transitively access non-public-API declarations.",
                ),
                InlineCalleeKind::Function(_) => (
                    crate::diag::names::NON_PUBLIC_CALL_FROM_PUBLIC_INLINE,
                    "Public-API inline function cannot access non-public-API function.",
                ),
            };
            if !self.suppresses_diagnostic(diagnostic.as_str()) {
                self.diags.error_named(
                    self.call_callee_name_span(call),
                    diagnostic,
                    message.to_string(),
                );
            }
        }
        true
    }

    fn format_inline_callee_fallback(
        name: &str,
        receiver: Option<Ty>,
        params: &[Ty],
        param_names: &[String],
        ret: Option<Ty>,
        owner: Option<TypeName>,
        is_constructor: bool,
    ) -> String {
        let formatted_params = params
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let param_name = param_names
                    .get(index)
                    .filter(|candidate| !candidate.is_empty())
                    .map_or_else(|| format!("p{index}"), |candidate| candidate.to_string());
                format!("{param_name}: {}", ty.source_name())
            })
            .collect::<Vec<_>>()
            .join(", ");
        if is_constructor {
            let owner_name =
                owner.map_or_else(String::new, |internal| Ty::obj_name(internal).source_name());
            return format!("constructor({formatted_params}): {owner_name}");
        }
        let receiver_prefix = receiver
            .map(|ty| format!("{}.", ty.source_name()))
            .unwrap_or_default();
        let return_name = ret.map_or_else(String::new, |ty| ty.source_name());
        format!("fun {receiver_prefix}{name}({formatted_params}): {return_name}")
    }

    fn inline_callee_source_display(
        &self,
        declaration: Option<crate::fir::DeclarationId>,
    ) -> Option<String> {
        let declaration = declaration?;
        let index = self.resolved_index?;
        super::symbol_display::source_declaration_display(index, declaration)
    }

    /// Report `LESS_VISIBLE_TYPE_IN_INLINE_ACCESSED_SIGNATURE_ERROR` when any type in an accessed
    /// callee's signature is less visible than (or unrelated to) the active inline body's
    /// effective visibility.
    fn check_less_visible_type_in_inline_accessed_signature(
        &mut self,
        call: ExprId,
        signature_types: impl IntoIterator<Item = Ty>,
        callee_display: impl FnOnce(&Self) -> Option<String>,
    ) {
        let Some(inline_vis) = self
            .inline_access
            .active_inline_visibilities
            .last()
            .copied()
            .flatten()
        else {
            return;
        };
        if matches!(
            inline_vis,
            EffectiveVisibility::PrivateInClass | EffectiveVisibility::PrivateInFile
        ) {
            return;
        }
        let diagnostic = crate::diag::names::LESS_VISIBLE_TYPE_IN_INLINE_ACCESSED_SIGNATURE_ERROR;
        if self.suppresses_diagnostic(diagnostic.as_str()) {
            return;
        }
        let exposed = signature_types
            .into_iter()
            .find_map(|ty| self.exposed_classifier_identity(ty, inline_vis));
        let Some((exposed_origin, exposed_vis)) = exposed else {
            return;
        };
        if !self
            .inline_access
            .reported_less_visible_inline_calls
            .insert(call)
        {
            return;
        }
        let Some(display) = callee_display(self) else {
            return;
        };
        let exposed_name = Ty::obj_name(exposed_origin).source_name();
        let exposed_vis_name = exposed_vis.name(&|c| self.classifier_display_name(c));
        let inline_vis_name = inline_vis.name(&|c| self.classifier_display_name(c));
        self.diags.error_named(
            self.call_callee_name_span(call),
            diagnostic,
            format!(
                "The signature of '{display}' contains '{exposed_vis_name}' type '{exposed_name}', but is accessed from '{inline_vis_name}' inline declaration."
            ),
        );
    }

    pub(super) fn check_top_level_call_inline_access(
        &mut self,
        call: ExprId,
        selected: &crate::libraries::FunctionInfo,
    ) {
        if self.inline_access.effective_public_api_depth == 0
            && self.inline_access.active_inline_visibilities.is_empty()
        {
            return;
        }
        let owner_classifier = selected.associated_classifier.or_else(|| {
            let declaration = selected.stable_declaration?;
            let index = self.resolved_index?;
            let owner = index.declaration_header(declaration)?.owner?;
            Some(index.classifier_header(owner)?.classifier)
        });
        if owner_classifier.is_some_and(|owner| self.classifier_is_local(owner))
            || selected
                .stable_declaration
                .and_then(|id| self.resolved_index?.declaration_header(id))
                .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS))
        {
            return;
        }
        let callee_is_public_api = owner_classifier
            .is_none_or(|o| self.classifier_is_public_api(o))
            && Self::is_public_api_for_inline_access(
                selected.visibility,
                &selected.callable.annotations,
            );
        if self.reject_non_public_api_from_public_inline(
            call,
            callee_is_public_api,
            InlineCalleeKind::Function(selected.flags.inline),
        ) {
            return;
        }
        let declared_params = selected
            .callable
            .declared_params
            .as_deref()
            .unwrap_or(&selected.callable.params);
        let declared_ret = selected
            .callable
            .declared_ret
            .unwrap_or(selected.callable.ret);
        let signature_types = owner_classifier
            .into_iter()
            .map(Ty::obj_name)
            .chain(selected.receiver)
            .chain(declared_params.iter().copied())
            .chain(std::iter::once(declared_ret));
        self.check_less_visible_type_in_inline_accessed_signature(
            call,
            signature_types,
            |checker| {
                checker
                    .inline_callee_source_display(selected.stable_declaration)
                    .or_else(|| {
                        Some(Self::format_inline_callee_fallback(
                            &selected.callable.name,
                            selected.receiver,
                            &selected.callable.params,
                            &selected.call_sig.param_names,
                            Some(selected.callable.ret),
                            owner_classifier,
                            false,
                        ))
                    })
            },
        );
    }

    pub(super) fn check_member_call_inline_access(
        &mut self,
        call: ExprId,
        selected: &crate::symbol_resolver::ResolvedMember,
    ) {
        if self.inline_access.effective_public_api_depth == 0
            && self.inline_access.active_inline_visibilities.is_empty()
        {
            return;
        }
        let owner_classifier = selected
            .member
            .owner
            .or_else(|| selected.declaring_receiver.and_then(|ty| ty.obj_internal()))
            .or_else(|| selected.receiver.obj_internal());
        if owner_classifier.is_some_and(|owner| self.classifier_is_local(owner)) {
            return;
        }
        let callee_is_public_api = owner_classifier
            .is_none_or(|o| self.classifier_is_public_api(o))
            && Self::is_public_api_for_inline_access(
                selected.member.visibility,
                &selected.member.annotations,
            );
        if self.reject_non_public_api_from_public_inline(
            call,
            callee_is_public_api,
            InlineCalleeKind::Function(selected.member.inline),
        ) {
            return;
        }
        let declared_params = selected
            .member
            .declared_params
            .as_deref()
            .unwrap_or(&selected.member.params);
        let declared_ret = selected.member.declared_ret.unwrap_or(selected.member.ret);
        let signature_types = owner_classifier
            .into_iter()
            .map(Ty::obj_name)
            .chain(selected.member.semantic_extension_receiver())
            .chain(declared_params.iter().copied())
            .chain(std::iter::once(declared_ret));
        self.check_less_visible_type_in_inline_accessed_signature(
            call,
            signature_types,
            |checker| {
                checker
                    .inline_callee_source_display(selected.member.stable_declaration)
                    .or_else(|| {
                        Some(Self::format_inline_callee_fallback(
                            &selected.member.name,
                            selected.member.semantic_extension_receiver(),
                            &selected.member.params,
                            &selected.member.call_sig.param_names,
                            Some(selected.member.ret),
                            owner_classifier,
                            false,
                        ))
                    })
            },
        );
    }

    pub(super) fn check_constructor_call_inline_access(
        &mut self,
        call: ExprId,
        target: &super::constructor_commitment::ResolvedConstructor,
    ) {
        if self.inline_access.effective_public_api_depth == 0
            && self.inline_access.active_inline_visibilities.is_empty()
        {
            return;
        }
        let owner = target.owner();
        if self.classifier_is_local(owner) {
            return;
        }
        let Some(ConstructorInlineAccessFacts {
            visibility,
            annotations,
            stable_declaration,
            params,
            param_names,
        }) = resolve_constructor_inline_access_facts(target)
        else {
            self.diags.error(
                self.span(call),
                format!(
                    "missing constructor declaration facts for inline access check on `{}`.",
                    owner.render()
                ),
            );
            return;
        };
        let callee_is_public_api = self.classifier_is_public_api(owner)
            && Self::is_public_api_for_inline_access(visibility, annotations);
        if self.reject_non_public_api_from_public_inline(
            call,
            callee_is_public_api,
            InlineCalleeKind::Constructor,
        ) {
            return;
        }
        let signature_types = std::iter::once(Ty::obj_name(owner)).chain(params.iter().copied());
        self.check_less_visible_type_in_inline_accessed_signature(
            call,
            signature_types,
            |checker| {
                checker
                    .inline_callee_source_display(stable_declaration)
                    .or_else(|| {
                        Some(Self::format_inline_callee_fallback(
                            "",
                            None,
                            params,
                            param_names,
                            None,
                            Some(owner),
                            true,
                        ))
                    })
            },
        );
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

struct ConstructorInlineAccessFacts<'a> {
    visibility: Visibility,
    annotations: &'a [TypeName],
    stable_declaration: Option<crate::fir::DeclarationId>,
    params: &'a [Ty],
    param_names: &'a [String],
}

fn resolve_constructor_inline_access_facts(
    target: &super::constructor_commitment::ResolvedConstructor,
) -> Option<ConstructorInlineAccessFacts<'_>> {
    match target {
        super::constructor_commitment::ResolvedConstructor::Source {
            stable_declaration,
            access,
            declaration_params,
            params,
            ..
        } => {
            let (visibility, annotations): (Visibility, &[TypeName]) = match access {
                super::constructor_commitment::SourceConstructorAccess::Declared {
                    visibility,
                    annotations,
                } => (*visibility, annotations.as_slice()),
                super::constructor_commitment::SourceConstructorAccess::Implicit { visibility } => {
                    (*visibility, &[])
                }
                super::constructor_commitment::SourceConstructorAccess::Missing => return None,
            };
            let sig_params = if declaration_params.is_empty() {
                params.as_slice()
            } else {
                declaration_params.as_slice()
            };
            Some(ConstructorInlineAccessFacts {
                visibility,
                annotations,
                stable_declaration: *stable_declaration,
                params: sig_params,
                param_names: &[],
            })
        }
        super::constructor_commitment::ResolvedConstructor::Plain { member, .. }
        | super::constructor_commitment::ResolvedConstructor::PlainSlots { member, .. } => {
            Some(ConstructorInlineAccessFacts {
                visibility: member.visibility,
                annotations: &member.annotations,
                stable_declaration: member.stable_declaration,
                params: member.declared_params.as_deref().unwrap_or(&member.params),
                param_names: &member.call_sig.param_names,
            })
        }
        super::constructor_commitment::ResolvedConstructor::Synthetic { ctor, .. } => {
            Some(ConstructorInlineAccessFacts {
                visibility: ctor.declaration.visibility,
                annotations: &ctor.declaration.annotations,
                stable_declaration: ctor.declaration.stable_declaration,
                params: ctor
                    .declaration
                    .declared_params
                    .as_deref()
                    .unwrap_or(&ctor.declaration.params),
                param_names: &ctor.declaration.call_sig.param_names,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{resolve_constructor_inline_access_facts, ConstructorInlineAccessFacts};
    use crate::libraries::LibraryMember;
    use crate::resolve::constructor_commitment::{ResolvedConstructor, SourceConstructorAccess};
    use crate::symbol_resolver::SyntheticCtorCall;
    use crate::types::{type_name, Ty, Visibility};

    #[test]
    fn missing_source_constructor_facts_are_rejected_without_fallback() {
        let target = ResolvedConstructor::Source {
            owner: type_name("test/C"),
            stable_declaration: None,
            access: SourceConstructorAccess::Missing,
            outer: None,
            primary: true,
            context_args: Vec::new(),
            declaration_params: Vec::new(),
            params: Vec::new(),
            argument_slots: Vec::new(),
            argument_bindings: Vec::new(),
            argument_types: Vec::new(),
            omitted: Vec::new(),
            vararg: None,
            default_masks: Vec::new(),
        };
        assert!(resolve_constructor_inline_access_facts(&target).is_none());
    }

    #[test]
    fn implicit_and_synthetic_constructors_keep_declared_visibility_and_annotations() {
        let implicit = ResolvedConstructor::Source {
            owner: type_name("test/Implicit"),
            stable_declaration: None,
            access: SourceConstructorAccess::Implicit {
                visibility: Visibility::Private,
            },
            outer: None,
            primary: true,
            context_args: Vec::new(),
            declaration_params: Vec::new(),
            params: Vec::new(),
            argument_slots: Vec::new(),
            argument_bindings: Vec::new(),
            argument_types: Vec::new(),
            omitted: Vec::new(),
            vararg: None,
            default_masks: Vec::new(),
        };
        let ConstructorInlineAccessFacts {
            visibility,
            annotations,
            ..
        } = resolve_constructor_inline_access_facts(&implicit).expect("implicit access facts");
        assert_eq!(visibility, Visibility::Private);
        assert!(annotations.is_empty());

        let mut declaration = LibraryMember::new("<init>".into(), Vec::new(), Ty::Unit, "".into());
        declaration.visibility = Visibility::Internal;
        declaration.annotations = vec![type_name("kotlin/PublishedApi")];
        let synthetic = ResolvedConstructor::Synthetic {
            owner: type_name("test/Synth"),
            outer: None,
            ctor: SyntheticCtorCall {
                declaration,
                descriptor: String::new(),
                real_params: Vec::new(),
                mask_count: 0,
            },
            annotation: None,
            context_args: Vec::new(),
            argument_slots: Vec::new(),
            omitted: Vec::new(),
            args: Vec::new(),
        };
        let ConstructorInlineAccessFacts {
            visibility,
            annotations,
            ..
        } = resolve_constructor_inline_access_facts(&synthetic).expect("synthetic access facts");
        assert_eq!(visibility, Visibility::Internal);
        assert_eq!(annotations, &[type_name("kotlin/PublishedApi")]);
    }
}
