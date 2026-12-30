//! Kotlin source-level member visibility and receiver constraints.

use super::*;

mod diagnostics;

pub(super) use diagnostics::{
    member_callable_message, owner_display, parameter_display, static_callable_message,
};

/// Whether the current compilation module declares `classifier` as an ordinary classifier.
///
/// This deliberately reads the module provider alone, not the federated resolver: dependency
/// classifiers stay visible for diagnostics but must not acquire same-module `internal` access.
/// The declaration facet is authoritative even while a streamed local classifier's full shape is
/// deferred, and its explicit `Ordinary` tag prevents a source typealias from claiming its target.
pub(super) fn module_declares_classifier(module: &dyn SymbolSource, classifier: TypeName) -> bool {
    let (namespace, name) = crate::symbol_source::SymbolNamespace::classifier_key(classifier);
    matches!(
        module.symbols(namespace, name).classifier_declaration.as_ref(),
        Some(crate::libraries::ClassifierDeclaration::Ordinary(declared))
            if *declared == classifier
    )
}

/// Facts a use site supplies to the one source-level visibility operation. Checking and signature
/// inference both call that operation; neither keeps a second copy of the rules.
pub(super) trait SourceMemberSite {
    fn visibility_suppressed(&self) -> bool;
    /// The use site's source package. `None` means the authoritative source record is absent;
    /// that is not the root package, and it does not grant package-private access.
    fn source_package(&self) -> Option<TypeName>;
    fn module_owns(&self, owner: TypeName) -> bool;
    fn internal_friend(
        &self,
        owner: TypeName,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool;
    fn access_classes(&self) -> Vec<TypeName>;
    fn protected_classes(&self) -> Vec<TypeName>;
    fn companion_of(&self, enclosing: TypeName) -> Option<TypeName>;
    fn is_subtype(&self, subclass: TypeName, superclass: TypeName) -> bool;
    fn receiver_assignable(&self, receiver: Ty, access_classifier: TypeName) -> bool;
}

/// Whether a member of `owner` with visibility `vis` is accessible from `site`. `internal` is
/// accessible when this module declares the owner or a friend module does. `private` reaches the
/// declaring class, classes lexically nested inside it, and a class whose companion declares the
/// member. `protected` reaches those plus any subclass of `owner`. A top-level site with no
/// enclosing class cannot see a non-public member. Java package-private declarations are
/// accessible from their declaring package.
/// The member-access operation when the selected dependency declaration has a stable provider
/// identity. The identity, rather than the package or classifier spelling, determines friendship.
pub(super) fn site_callable_accessible(
    site: &impl SourceMemberSite,
    vis: Visibility,
    owner: TypeName,
    callable: Option<crate::fir::ExternalCallableId>,
) -> bool {
    if site.visibility_suppressed() {
        return true;
    }
    match vis {
        Visibility::Public => true,
        Visibility::Internal => site.module_owns(owner) || site.internal_friend(owner, callable),
        Visibility::PackagePrivate => site.source_package() == Some(owner.namespace()),
        Visibility::Private | Visibility::Protected => {
            // Access is lexical, so the enclosing chain is walked, not the receiver chain: a
            // nested class has no outer receiver, yet it sits inside its outer class's body and
            // can reach that class's private members, including its companion's. Reaching down
            // from an enclosing class is the companion's privilege alone.
            site.access_classes().into_iter().any(|enclosing| {
                let companion = site.companion_of(enclosing);
                let nested_in_owner = std::iter::successors(enclosing.nested_owner(), |current| {
                    current.nested_owner()
                })
                .any(|ancestor| ancestor == owner);
                enclosing == owner
                    || nested_in_owner
                    || companion == Some(owner)
                    || (vis == Visibility::Protected
                        && (site.is_subtype(enclosing, owner)
                            || companion
                                .is_some_and(|companion| site.is_subtype(companion, owner))
                            || companion_of_extended_superclass(site, owner)))
            })
        }
    }
}

/// Whether `owner` is the companion object of a class a class enclosing the site extends. kotlinc
/// sees a protected member of such a companion from the subclass, then reports the platforms that
/// cannot compile the use (`SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC`).
pub(super) fn companion_of_extended_superclass(
    site: &impl SourceMemberSite,
    owner: TypeName,
) -> bool {
    owner.nested_owner().is_some_and(|outer| {
        site.companion_of(outer) == Some(owner)
            && site
                .access_classes()
                .into_iter()
                .any(|enclosing| enclosing != outer && site.is_subtype(enclosing, outer))
    })
}

/// [`site_callable_accessible`], plus the protected-receiver constraint.
pub(super) fn site_receiver_callable_accessible(
    site: &impl SourceMemberSite,
    vis: Visibility,
    owner: TypeName,
    receiver: Ty,
    callable: Option<crate::fir::ExternalCallableId>,
) -> bool {
    if !site_callable_accessible(site, vis, owner, callable) {
        return false;
    }
    vis != Visibility::Protected
        || (companion_of_extended_superclass(site, owner)
            && site.receiver_assignable(receiver, owner))
        || site
            .protected_classes()
            .into_iter()
            .flat_map(|enclosing| std::iter::once(enclosing).chain(site.companion_of(enclosing)))
            .any(|access_classifier| {
                (access_classifier == owner || site.is_subtype(access_classifier, owner))
                    && site.receiver_assignable(receiver, access_classifier)
            })
}

impl SourceMemberSite for Checker<'_> {
    fn visibility_suppressed(&self) -> bool {
        self.visibility_access_suppressed()
    }

    fn source_package(&self) -> Option<TypeName> {
        Some(self.source_package_name())
    }

    fn module_owns(&self, owner: TypeName) -> bool {
        module_declares_classifier(&self.module, owner)
    }

    fn internal_friend(
        &self,
        owner: TypeName,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        self.libraries
            .dependency_access_policy()
            .internal_callable_accessible_in(Some(self.file_index), callable, owner)
    }

    fn access_classes(&self) -> Vec<TypeName> {
        self.access_context_class_names()
    }

    fn protected_classes(&self) -> Vec<TypeName> {
        self.lexical_source_class_names()
    }

    fn companion_of(&self, enclosing: TypeName) -> Option<TypeName> {
        self.resolver().classifier(enclosing).and_then(|class| {
            class
                .companion_object
                .as_ref()
                .map(|(_, companion)| *companion)
        })
    }

    fn is_subtype(&self, subclass: TypeName, superclass: TypeName) -> bool {
        self.obj_name_is_subtype(subclass, superclass)
    }

    fn receiver_assignable(&self, receiver: Ty, access_classifier: TypeName) -> bool {
        self.receiver_is_assignable(receiver, Ty::obj_name(access_classifier))
    }
}

/// The checker's callable visibility, read by the resolver's overload selection so a candidate
/// this site cannot see ranks below every visible applicable candidate.
///
/// A `@Suppress` of the visibility errors silences the diagnostic of a call that resolved to an
/// invisible candidate; it does not make that candidate visible, so the ranking reads the real
/// visibility. Without it a protected `Object.clone` would outrank a visible `T.clone()` extension.
impl crate::symbol_resolver::CallableAccessSite for Checker<'_> {
    fn callable_visible(&self, candidate: &crate::libraries::FunctionInfo, receiver: Ty) -> bool {
        self.candidate_visible(candidate, Some(receiver))
    }
}

/// The checker's access site with its visibility suppression ignored.
struct UnsuppressedVisibility<'c, 'a>(&'c Checker<'a>);

impl SourceMemberSite for UnsuppressedVisibility<'_, '_> {
    fn visibility_suppressed(&self) -> bool {
        false
    }

    fn source_package(&self) -> Option<TypeName> {
        self.0.source_package()
    }

    fn module_owns(&self, owner: TypeName) -> bool {
        self.0.module_owns(owner)
    }

    fn internal_friend(
        &self,
        owner: TypeName,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        self.0.internal_friend(owner, callable)
    }

    fn access_classes(&self) -> Vec<TypeName> {
        self.0.access_classes()
    }

    fn protected_classes(&self) -> Vec<TypeName> {
        self.0.protected_classes()
    }

    fn companion_of(&self, enclosing: TypeName) -> Option<TypeName> {
        self.0.companion_of(enclosing)
    }

    fn is_subtype(&self, subclass: TypeName, superclass: TypeName) -> bool {
        self.0.is_subtype(subclass, superclass)
    }

    fn receiver_assignable(&self, receiver: Ty, access_classifier: TypeName) -> bool {
        self.0.receiver_assignable(receiver, access_classifier)
    }
}

impl<'a> Checker<'a> {
    pub(super) fn source_callable_visible(
        &self,
        candidate: &crate::libraries::FunctionInfo,
    ) -> bool {
        self.suppresses_diagnostic("INVISIBLE_REFERENCE")
            || self.suppresses_diagnostic("INVISIBLE_MEMBER")
            || self.source_callable_declared_visible(candidate)
    }

    /// [`Self::source_callable_visible`] with a `@Suppress` of the visibility errors ignored.
    fn source_callable_declared_visible(&self, candidate: &crate::libraries::FunctionInfo) -> bool {
        if candidate.associated_access_owner.is_some() {
            return self
                .resolver()
                .with_visibility_suppression(false)
                .associated_function_accessible(candidate);
        }
        // A constructor's access is owned by its classifier and checked when it is committed.
        if candidate.constructor.is_some()
            || !matches!(
                candidate.kind,
                crate::libraries::FnKind::TopLevel | crate::libraries::FnKind::Extension
            )
        {
            return true;
        }
        crate::callable_access::source_callable_accessible(
            candidate.visibility,
            candidate.source_file,
            Some(self.file_index),
            || {
                self.libraries
                    .dependency_access_policy()
                    .internal_callable_accessible_in(
                        Some(self.file_index),
                        candidate.callable.external_identity,
                        candidate.callable.owner,
                    )
            },
        )
    }

    /// An instance member the reference site cannot see does not shadow an applicable extension:
    /// `Col::clone` names the extension when `Object.clone` is protected. Without an extension the
    /// member stays, so the reference reports the member's visibility.
    pub(super) fn hidden_members_yield_to_extensions(
        &self,
        receiver: Ty,
        mut candidates: CallableRefCandidates,
    ) -> CallableRefCandidates {
        if self.drop_members_hidden_by_extensions(receiver, &mut candidates.overloads) {
            candidates.method = crate::symbol_resolver::select_instance_reference_from_functions(
                self,
                receiver,
                &candidates.overloads,
            );
        }
        // A property the site cannot see yields to a visible extension property the same way.
        if candidates
            .extension_property
            .as_ref()
            .is_some_and(|extension| self.property_reference_visible(extension))
            && candidates
                .property
                .as_ref()
                .is_some_and(|property| !self.property_reference_visible(property))
        {
            candidates.property = None;
        }
        candidates
    }

    /// Whether the reference site can see the getter of a resolved property.
    fn property_reference_visible(
        &self,
        property: &crate::symbol_resolver::ResolvedPropertyRef,
    ) -> bool {
        self.callable_accessible(
            property.getter_visibility,
            property.getter.owner,
            property.getter.external_identity,
        )
    }

    /// Drop the members of `receiver` the site cannot see when a visible extension of the same
    /// name is a candidate too, so the extension is selected instead of the member's access error.
    /// Returns whether a member was dropped.
    pub(super) fn drop_members_hidden_by_extensions(
        &self,
        receiver: Ty,
        overloads: &mut Vec<crate::libraries::FunctionInfo>,
    ) -> bool {
        if !overloads
            .iter()
            .any(|candidate| candidate.is_extension() && self.source_callable_visible(candidate))
        {
            return false;
        }
        let before = overloads.len();
        overloads.retain(|candidate| {
            candidate.kind != crate::libraries::FnKind::Member
                || self.member_candidate_accessible(candidate, Some(receiver))
        });
        overloads.len() != before
    }

    /// Reject an inaccessible selected constructor after diagnosing its local inference result.
    /// Evidence from the rejected call is never published into the committed-call sidecar.
    /// Whether the call site may use the selected constructor `member` of `owner`.
    pub(super) fn constructor_accessible(
        &self,
        owner: TypeName,
        member: &crate::libraries::LibraryMember,
    ) -> bool {
        self.callable_accessible(member.visibility, owner, member.external_identity)
            || self.suppresses_diagnostic("INVISIBLE_REFERENCE")
    }

    /// Whether the call site sees a constructor of `owner`, for ranking it among overloads: as
    /// [`Self::candidate_visible`], with a `@Suppress` of the visibility errors ignored.
    pub(super) fn constructor_visible(
        &self,
        owner: TypeName,
        visibility: Visibility,
        identity: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        site_callable_accessible(&UnsuppressedVisibility(self), visibility, owner, identity)
    }

    /// Report a selected superclass constructor the site cannot see, as kotlinc's
    /// `INVISIBLE_REFERENCE` at the call. Returns whether it was reported.
    pub(super) fn report_invisible_super_constructor(
        &mut self,
        span: Span,
        candidate: &CtorDelegationCandidate,
    ) -> bool {
        if candidate.visible {
            return false;
        }
        let ResolvedCtorDelegationTarget::Super {
            owner,
            stable_declaration,
            external_identity,
            ..
        } = &candidate.target
        else {
            return false;
        };
        let Some(base) = self.resolved_type_name(*owner) else {
            return false;
        };
        let Some(member) = base.constructors.iter().find(|member| {
            stable_declaration.is_some() && member.stable_declaration == *stable_declaration
                || external_identity.is_some() && member.external_identity == *external_identity
        }) else {
            return false;
        };
        let message = diagnostics::constructor_message(&self.fed_source(), *owner, member);
        self.diags
            .error_named(span, crate::diag::names::INVISIBLE_REFERENCE, message);
        true
    }

    /// Report a selected constructor that no later tower level displaced.
    pub(super) fn report_invisible_constructor(
        &mut self,
        call: ExprId,
        invisible: &super::provider_constructor_selection::InvisibleConstructor,
    ) {
        if let Some(bindings) = &invisible.bindings {
            self.report_rejected_constructor_type_arguments(
                call,
                invisible.owner,
                &invisible.classifier,
                bindings,
            );
        }
        self.diags.error_named(
            self.call_callee_name_span(call),
            crate::diag::names::INVISIBLE_REFERENCE,
            diagnostics::constructor_message(
                &self.fed_source(),
                invisible.owner,
                &invisible.member,
            ),
        );
    }

    /// Whether a member candidate is accessible through the call's receiver. Kotlin ranks an
    /// inaccessible member below every accessible candidate: an applicable extension takes the
    /// call (`clone()` declared beside the protected `Object.clone`), and the member is reported
    /// as inaccessible only when nothing accessible applies. Top-level and extension candidates
    /// are filtered by [`Self::source_callable_visible`] before applicability, and constructors
    /// keep their own access diagnostic.
    pub(super) fn member_candidate_accessible(
        &self,
        candidate: &crate::libraries::FunctionInfo,
        receiver: Option<Ty>,
    ) -> bool {
        if candidate.kind != crate::libraries::FnKind::Member {
            return true;
        }
        let site = UnsuppressedVisibility(self);
        let owner = candidate.callable.owner_type();
        let identity = candidate.callable.external_identity;
        match receiver {
            Some(receiver) => site_receiver_callable_accessible(
                &site,
                candidate.visibility,
                owner,
                crate::symbol_resolver::member_scope_receiver(receiver),
                identity,
            ),
            None => site_callable_accessible(&site, candidate.visibility, owner, identity),
        }
    }

    /// Whether this site can see a candidate of any kind, a `@Suppress` of the visibility errors
    /// ignored. Kotlin ranks a visibility error below every resolved candidate, so overload
    /// selection keeps the visible applicable candidates when any exists; the suppression only lets
    /// an invisible candidate stand, at its own tower level, when none does.
    pub(super) fn candidate_visible(
        &self,
        candidate: &crate::libraries::FunctionInfo,
        receiver: Option<Ty>,
    ) -> bool {
        self.member_candidate_accessible(candidate, receiver)
            && self.source_callable_declared_visible(candidate)
            && candidate.constructor.is_none_or(|constructor| {
                self.constructor_visible(
                    constructor.classifier,
                    candidate.visibility,
                    candidate.callable.external_identity,
                )
            })
    }

    /// [`Self::selected_member_accessible`] with a `@Suppress` of the visibility errors ignored.
    /// The suppression silences the diagnostic of a call that resolved to an invisible member; it
    /// does not make that member rank with the visible candidates of a nearer tower rung.
    pub(super) fn selected_member_visible(
        &self,
        selected: &crate::symbol_resolver::ResolvedMember,
        owner: TypeName,
    ) -> bool {
        site_receiver_callable_accessible(
            &UnsuppressedVisibility(self),
            selected.member.visibility,
            owner,
            selected.receiver,
            selected.member.external_identity,
        )
    }

    pub(super) fn selected_member_accessible(
        &self,
        selected: &crate::symbol_resolver::ResolvedMember,
        owner: TypeName,
    ) -> bool {
        self.receiver_callable_accessible(
            selected.member.visibility,
            owner,
            selected.receiver,
            selected.member.external_identity,
        )
    }

    /// Whether one already-selected dependency callable is visible from the current site.
    pub(super) fn callable_accessible(
        &self,
        vis: Visibility,
        owner: TypeName,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        site_callable_accessible(self, vis, owner, callable)
    }

    pub(super) fn receiver_callable_accessible(
        &self,
        vis: Visibility,
        owner: TypeName,
        receiver: Ty,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        site_receiver_callable_accessible(self, vis, owner, receiver, callable)
    }

    /// Whether the site may access a receiver's property: [`Self::receiver_property_visible`], or
    /// any property under a `@Suppress` of the visibility errors.
    pub(super) fn receiver_property_accessible(
        &self,
        visibility: Visibility,
        owner: TypeName,
        receiver: Ty,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        self.visibility_access_suppressed()
            || self.receiver_property_visible(visibility, owner, receiver, callable)
    }

    /// A receiver property's visibility, a `@Suppress` of the visibility errors ignored: what a
    /// property read ranks by, so an invisible member property yields to a visible extension
    /// property whether or not its access error is suppressed. A protected member of a
    /// superclass's companion is visible from the subclass like any other callable; the platform
    /// reports the uses it cannot compile ([`Self::report_companion_protected_subclass_use`]).
    pub(super) fn receiver_property_visible(
        &self,
        visibility: Visibility,
        owner: TypeName,
        receiver: Ty,
        callable: Option<crate::fir::ExternalCallableId>,
    ) -> bool {
        site_receiver_callable_accessible(
            &UnsuppressedVisibility(self),
            visibility,
            owner,
            receiver,
            callable,
        )
    }

    /// Record a property read selected from a static scope. That scope also holds the outer-class
    /// storage of a superclass companion's `const` or `@JvmField` property, which is accessed as
    /// that companion's member and reported like one.
    pub(super) fn record_static_scope_property_read(
        &mut self,
        expression: ExprId,
        name: &str,
        property: &crate::libraries::PropertyInfo,
    ) {
        if let Some(companion) = property.associated_access_owner {
            let span = self.member_name_span(expression, name);
            self.report_companion_protected_subclass_use(
                property.visibility,
                companion,
                property.stable_declaration,
                property.getter.external_identity,
                property.is_const || property.metadata_constant_read,
                span,
            );
        }
        self.record_associated_property_read(expression, property);
    }

    /// kotlinc's `SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC`: a class extending another
    /// class uses a protected member of that superclass's companion object, which the platform
    /// compiles only when the member is also a static member of the superclass. A use through a
    /// generic superclass is not reported: kotlinc reports it only from the 2.5 language feature
    /// `ReportSubclassCantCallCompanionProtectedNonStaticWithGenerics`. Returns whether the use
    /// was reported.
    pub(super) fn report_companion_protected_subclass_use(
        &mut self,
        visibility: Visibility,
        owner: TypeName,
        declaration: Option<crate::fir::DeclarationId>,
        external: Option<crate::fir::ExternalCallableId>,
        is_const: bool,
        span: Span,
    ) -> bool {
        if visibility != Visibility::Protected || self.visibility_access_suppressed() {
            return false;
        }
        let Some(outer) = owner.nested_owner() else {
            return false;
        };
        if !companion_of_extended_superclass(self, owner)
            || self
                .access_classes()
                .into_iter()
                .any(|enclosing| enclosing == outer || enclosing.nested_owner() == Some(outer))
        {
            return false;
        }
        use crate::symbol_source::CompanionMemberDeclaration;
        let declaration = match (declaration, self.resolved_index, external) {
            (Some(declaration), Some(index), _) => CompanionMemberDeclaration::Source {
                annotations: index.declaration_annotations(declaration),
                is_const,
            },
            (None, _, Some(external)) => CompanionMemberDeclaration::Dependency(external),
            _ => return false,
        };
        if self.libraries.companion_protected_member_exposure(
            crate::symbol_source::CompanionMember {
                outer,
                declaration,
                fields_exposed: self.file.language.protected_super_companion_fields_exposed,
            },
        ) != Some(false)
        {
            return false;
        }
        let generic = self
            .resolver()
            .classifier(outer)
            .is_some_and(|class| !class.type_params.is_empty());
        if generic {
            return self.report_feature_deprecation(
                span,
                self.file
                    .language
                    .subclass_companion_protected_with_generics
                    .clone(),
                DeprecationNames {
                    error: crate::diag::names::SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC,
                    warning:
                        crate::diag::names::SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC_WARNING,
                },
                crate::diagnostic_wording::SUBCLASS_COMPANION_PROTECTED_MESSAGE,
            );
        }
        if self.suppresses_diagnostic("SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC") {
            return true;
        }
        self.diags.error_named(
            span,
            crate::diag::names::SUBCLASS_CANT_CALL_COMPANION_PROTECTED_NON_STATIC,
            crate::diagnostic_wording::SUBCLASS_COMPANION_PROTECTED_MESSAGE,
        );
        true
    }

    /// [`Self::report_companion_protected_subclass_use`] for a reference to a member function.
    pub(super) fn report_companion_protected_member_reference(
        &mut self,
        expression: ExprId,
        member: &crate::libraries::LibraryMember,
    ) {
        let Some(owner) = member.owner else {
            return;
        };
        let span = self.member_name_span(expression, &member.name);
        self.report_companion_protected_subclass_use(
            member.visibility,
            owner,
            member.stable_declaration,
            member.external_identity,
            false,
            span,
        );
    }

    /// Report an access denial under kotlinc's `INVISIBLE_REFERENCE`.
    pub(super) fn report_invisible_reference(&mut self, span: Span, message: impl Into<String>) {
        self.diags
            .error_named(span, crate::diag::names::INVISIBLE_REFERENCE, message);
    }

    /// Emit kotlinc's access diagnostic when a member of `owner` with visibility `vis` is not
    /// reachable from the current site.
    pub(super) fn reject_if_inaccessible(
        &mut self,
        vis: Visibility,
        name: &str,
        owner: TypeName,
        span: Span,
    ) -> bool {
        self.reject_callable_if_inaccessible(vis, name, owner, None, span)
    }

    pub(super) fn reject_callable_if_inaccessible(
        &mut self,
        vis: Visibility,
        name: &str,
        owner: TypeName,
        callable: Option<crate::fir::ExternalCallableId>,
        span: Span,
    ) -> bool {
        if !self.callable_accessible(vis, owner, callable)
            && !self.suppresses_diagnostic("INVISIBLE_REFERENCE")
        {
            let kind = match vis {
                Visibility::Private => "private",
                Visibility::Protected => "protected",
                Visibility::Internal => "internal",
                Visibility::PackagePrivate => "package-private",
                Visibility::Public => "public",
            };
            self.diags.error_named(
                span,
                crate::diag::names::INVISIBLE_REFERENCE,
                format!(
                    "cannot access '{name}': it is {kind} in '{}'",
                    owner.render()
                ),
            );
            true
        } else {
            false
        }
    }

    /// Report a selected member the site cannot see with kotlinc's complete declaration message
    /// (`cannot access 'fun get(i: Int): String': it is protected in 'B'.`). Returns whether the
    /// member was rejected.
    pub(super) fn reject_inaccessible_selected_member(
        &mut self,
        span: Span,
        selected: &crate::symbol_resolver::ResolvedMember,
    ) -> bool {
        let Some(owner) = selected.member.owner else {
            return false;
        };
        if self.receiver_callable_accessible(
            selected.member.visibility,
            owner,
            selected.receiver,
            selected.member.external_identity,
        ) || self.suppresses_diagnostic("INVISIBLE_REFERENCE")
        {
            return self.report_companion_protected_subclass_use(
                selected.member.visibility,
                owner,
                selected.member.stable_declaration,
                selected.member.external_identity,
                false,
                span,
            );
        }
        let visibility = match selected.member.visibility {
            Visibility::Private => "private",
            Visibility::Internal => "internal",
            Visibility::PackagePrivate => "package-private",
            Visibility::Protected => "protected",
            Visibility::Public => "public",
        };
        let message = member_callable_message(
            &self.fed_source(),
            self.resolved_index,
            &selected.member,
            owner,
            visibility,
        );
        self.diags
            .error_named(span, crate::diag::names::INVISIBLE_REFERENCE, message);
        true
    }

    /// Emit an access rejection for one already-selected semantic function declaration.
    pub(super) fn reject_function_if_inaccessible(
        &mut self,
        function: &crate::libraries::FunctionInfo,
        owner: TypeName,
        span: Span,
    ) -> bool {
        if self.callable_accessible(
            function.visibility,
            owner,
            function.callable.external_identity,
        ) || self.suppresses_diagnostic("INVISIBLE_REFERENCE")
        {
            return self.report_companion_protected_subclass_use(
                function.visibility,
                owner,
                function.stable_declaration,
                function.callable.external_identity,
                false,
                span,
            );
        }
        let visibility = match function.visibility {
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Internal => "internal",
            Visibility::PackagePrivate => "package-private",
            Visibility::Public => "public",
        };
        let source = self.fed_source();
        let message = diagnostics::function_callable_message(
            &source,
            self.resolved_index,
            function,
            owner,
            visibility,
        );
        self.diags
            .error_named(span, crate::diag::names::INVISIBLE_REFERENCE, message);
        true
    }

    /// Report a member access of `expression` that resolved to a Java field behind the Kotlin
    /// property `shadowing` hides.
    pub(super) fn report_shadowed_member(
        &mut self,
        shadowing: Option<crate::symbol_resolver::ShadowingKotlinProperty>,
        name: &str,
        expression: ExprId,
    ) {
        let span = self.member_name_span(expression, name);
        self.report_java_field_shadowed(shadowing, name, span);
    }

    /// Report an assignment `statement` whose target resolved to a Java field behind the Kotlin
    /// property `shadowing` hides.
    pub(super) fn report_shadowed_assignment(
        &mut self,
        shadowing: Option<crate::symbol_resolver::ShadowingKotlinProperty>,
        name: &str,
        statement: StmtId,
    ) {
        let span = self.assignment_target_span(statement);
        self.report_java_field_shadowed(shadowing, name, span);
    }

    /// Report an access that resolved to a Java field behind the Kotlin property `shadowing`
    /// hides, unless the language admits the field access.
    fn report_java_field_shadowed(
        &mut self,
        shadowing: Option<crate::symbol_resolver::ShadowingKotlinProperty>,
        name: &str,
        span: Span,
    ) {
        let Some(shadowing) = shadowing else {
            return;
        };
        if self
            .file
            .language
            .proper_field_access_behind_kotlin_property
        {
            return;
        }
        let ty = self.diagnostic_type_name(shadowing.ty, &[shadowing.ty]);
        let keyword = if shadowing.mutable { "var" } else { "val" };
        let report = crate::diagnostic_wording::java_field_shadowed_by_kotlin_property(&format!(
            "{keyword} {name}: {ty}"
        ));
        self.diags.report_error(span, report);
    }

    /// Render an already-established semantic property-access rejection. The caller owns receiver
    /// and lexical accessibility; the provider contributes only the declaration label used by the
    /// diagnostic (for example Java's `field name: Type!`).
    pub(super) fn report_inaccessible_property(
        &mut self,
        visibility: Visibility,
        name: &str,
        ty: Ty,
        owner: TypeName,
        property: Option<crate::fir::ExternalPropertyId>,
        span: Span,
    ) {
        if self.visibility_access_suppressed() {
            return;
        }
        let label = property.and_then(|property| {
            self.libraries
                .external_property_diagnostic_label(property, name, ty)
        });
        let Some(label) = label else {
            self.reject_if_inaccessible(visibility, name, owner, span);
            return;
        };
        let visibility = match visibility {
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Internal => "internal",
            Visibility::PackagePrivate => "package-private",
            Visibility::Public => "public",
        };
        self.diags.error_named(
            span,
            crate::diag::names::INVISIBLE_REFERENCE,
            format!(
                "cannot access '{label}': it is {visibility} in '{}'.",
                owner_display(owner),
            ),
        );
    }

    /// Whether a property reference at this receiver exposes its setter. An inaccessible setter,
    /// including a protected setter whose receiver is not the accessing class, is absent.
    pub(super) fn property_reference_exposes_setter(
        &self,
        property: &crate::symbol_resolver::ResolvedPropertyRef,
        receiver: Ty,
    ) -> bool {
        property.setter.is_some()
            && self.receiver_callable_accessible(
                property.setter_visibility,
                property.getter.owner,
                receiver,
                property
                    .setter
                    .as_ref()
                    .and_then(|setter| setter.external_identity),
            )
    }
}

#[cfg(test)]
mod tests {
    /// The production frontend's stable declaration index must prove that an internal member
    /// belongs to this compilation.
    #[test]
    fn production_checker_uses_module_identity_for_internal_members() {
        let source = "package first\n\
                      class Owner { internal fun hidden(): Int = 1 }\n\
                      fun use(owner: Owner): Int = owner.hidden()";
        let mut diagnostics = crate::diag::DiagSink::new();
        let _ = crate::frontend::analyze_source_standalone(source, &mut diagnostics);

        assert_eq!(
            diagnostics
                .diags
                .iter()
                .map(|diagnostic| diagnostic.msg.as_str())
                .collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
    }

    /// An access denial carries kotlinc's `INVISIBLE_REFERENCE`.
    #[test]
    fn access_denials_report_kotlincs_invisible_reference() {
        let mut diagnostics = crate::diag::DiagSink::new();
        let _ = crate::frontend::analyze_source_standalone(
            "class Owner { private fun hidden() = 1 }\nfun use(owner: Owner) { owner.hidden() }\n",
            &mut diagnostics,
        );

        assert_eq!(
            diagnostics
                .diags
                .iter()
                .map(|diagnostic| (diagnostic.name, diagnostic.msg.as_str()))
                .collect::<Vec<_>>(),
            [(
                Some(crate::diag::names::INVISIBLE_REFERENCE),
                "cannot access 'fun hidden(): Int': it is private in 'Owner'."
            )]
        );
    }

    struct PackageSite(Option<crate::types::TypeName>);

    impl super::SourceMemberSite for PackageSite {
        fn visibility_suppressed(&self) -> bool {
            false
        }
        fn source_package(&self) -> Option<crate::types::TypeName> {
            self.0
        }
        fn module_owns(&self, _: crate::types::TypeName) -> bool {
            false
        }
        fn internal_friend(
            &self,
            _: crate::types::TypeName,
            _: Option<crate::fir::ExternalCallableId>,
        ) -> bool {
            false
        }
        fn access_classes(&self) -> Vec<crate::types::TypeName> {
            Vec::new()
        }
        fn protected_classes(&self) -> Vec<crate::types::TypeName> {
            Vec::new()
        }
        fn companion_of(&self, _: crate::types::TypeName) -> Option<crate::types::TypeName> {
            None
        }
        fn is_subtype(&self, _: crate::types::TypeName, _: crate::types::TypeName) -> bool {
            false
        }
        fn receiver_assignable(&self, _: crate::types::Ty, _: crate::types::TypeName) -> bool {
            false
        }
    }

    #[test]
    fn a_missing_source_record_does_not_grant_root_package_access() {
        let owner = crate::types::type_name("RootClass");
        assert_eq!(owner.namespace(), crate::types::TypeName::ROOT);
        assert!(!super::site_callable_accessible(
            &PackageSite(None),
            crate::types::Visibility::PackagePrivate,
            owner,
            None,
        ));
        assert!(super::site_callable_accessible(
            &PackageSite(Some(crate::types::TypeName::ROOT)),
            crate::types::Visibility::PackagePrivate,
            owner,
            None,
        ));
    }
}
