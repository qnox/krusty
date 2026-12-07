//! Opt-in requirements: kotlinc's `FirOptInUsageAccessChecker`, `FirOptInUsageQualifierChecker` and
//! `FirOptInUsageTypeRefChecker`.
//!
//! A declaration annotated with a marker class, one that is itself annotated `@RequiresOptIn`,
//! may be used only where that requirement is accepted: by `-opt-in=<marker>`, or by an enclosing
//! element annotated with the marker or with `@OptIn(Marker::class)` (see [`super::lexical_policies`]).
//! Each use is reported at the reference: the called or read name, the constructed classifier, the
//! qualifier, or the written type.
//!
//! A classifier's requirements include those of the classifiers it is nested in. A constructor
//! carries its classifier's; any other member carries only its own, since the dispatch receiver
//! that reaches it is checked as a use of its own.

use super::*;

/// What using one declaration requires: an opt-in (kotlinc's `Experimentality`) or a newer API
/// version than this compilation selected (`@SinceKotlin`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum UsageRequirement {
    OptIn(OptInRequirement),
    SinceKotlin(crate::language_version::LanguageVersion),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct OptInRequirement {
    marker: TypeName,
    warning: bool,
    message: Option<String>,
}

impl Checker<'_> {
    /// Report the opt-in requirements of the declaration expression `expression` uses, when its
    /// position does not accept them.
    pub(super) fn check_expression_opt_in(&mut self, scope: &CheckerScope<'_>, expression: ExprId) {
        if self.discover_anonymous_captures {
            return;
        }
        if let Some((qualifier, classifier)) = self.classifier_qualifier(expression) {
            let mut requirements = Vec::new();
            self.add_reference_availability(classifier, &mut requirements);
            self.add_classifier_requirements(classifier, &mut requirements);
            self.report_opt_in_requirements(self.span(qualifier), &requirements);
        }
        if let Some((span, requirements)) = self.expression_opt_in_requirements(expression) {
            self.report_opt_in_requirements(span, &requirements);
        }
        if let Some(declared) = self.local_variable_read(scope, expression) {
            let mut requirements = Vec::new();
            self.add_type_requirements(declared, &mut requirements);
            self.report_opt_in_requirements(self.span(expression), &requirements);
        }
    }

    /// The declared type of the local variable or parameter `expression` reads. A variable's
    /// declared type is part of its signature, as a function's return type is.
    pub(super) fn local_variable_read(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Option<Ty> {
        let Expr::Name(name) = self.file.expr(expression) else {
            return None;
        };
        if self.expr_lowers.contains_key(&expression) {
            return None;
        }
        Some(self.lookup(scope, name)?.declared_ty)
    }

    /// Report the opt-in requirements of the classifier written type reference `reference` names.
    pub(super) fn check_type_reference_opt_in(&mut self, reference: &TypeRef, resolved: Ty) {
        if self.discover_anonymous_captures || reference.is_import() || reference.is_annotation() {
            return;
        }
        let mut requirements = Vec::new();
        if let Some(classifier) = resolved.non_null().kotlin_class_internal() {
            self.add_reference_availability(classifier, &mut requirements);
        }
        self.add_type_requirements(resolved, &mut requirements);
        // A `vararg` parameter's type is the array of the element written here (`UByteArray`).
        if reference.is_vararg_element() {
            self.add_type_requirements(
                semantic_value_parameter_ty(resolved, true),
                &mut requirements,
            );
        }
        self.report_opt_in_requirements(reference.span, &requirements);
    }

    /// Check the selected classifier when written as an annotation application.
    pub(super) fn check_annotation_opt_in(&mut self, span: Span, classifier: TypeName) {
        let mut requirements = Vec::new();
        self.add_reference_availability(classifier, &mut requirements);
        self.add_classifier_requirements(classifier, &mut requirements);
        self.report_opt_in_requirements(span, &requirements);
    }

    /// The supertype references class `class` lists, each with its type as published with the
    /// class header in Pass 1. Empty when the published supertypes do not pair with the written
    /// references: an implicit superclass has no reference to report at.
    pub(super) fn declared_supertype_references(
        &self,
        class: &ClassDecl,
        owner: Option<TypeName>,
    ) -> Vec<(TypeRef, Ty)> {
        let Some(header) = owner
            .and_then(|owner| self.resolver().classifier(owner))
            .and_then(|classifier| classifier.stable_declaration)
            .zip(self.resolved_index)
            .and_then(|(declaration, index)| index.classifier_header(declaration))
        else {
            return Vec::new();
        };
        let supertypes = header
            .declared_supertypes()
            .map(|supertype| supertype.get())
            .collect::<Vec<_>>();
        let mut references = class.supertypes.clone();
        references.extend(class.base_class.as_deref().map(|base| {
            base_class_type_ref(
                base,
                &class.base_type_args,
                class.base_class_span.unwrap_or(class.span),
            )
        }));
        references.sort_by_key(|reference| reference.span.lo);
        if references.len() != supertypes.len() {
            return Vec::new();
        }
        references.into_iter().zip(supertypes).collect()
    }

    /// Report a declaration type finalized in Pass 1, and each type argument written in it, as
    /// [`Self::check_type_reference_opt_in`] reports a reference the body check resolves.
    pub(super) fn check_finalized_type_reference_opt_in(
        &mut self,
        reference: &TypeRef,
        resolved: Ty,
    ) {
        self.check_type_reference_opt_in(reference, resolved);
        let arguments = resolved.non_null().type_args();
        for (argument, resolved) in reference.targs.iter().zip(arguments) {
            if !argument.is_star_projection() {
                self.check_finalized_type_reference_opt_in(argument, resolved.projection_read_ty());
            }
        }
    }

    /// The requirements of a classifier type and of its type arguments.
    fn add_type_requirements(&self, ty: Ty, requirements: &mut Vec<UsageRequirement>) {
        let ty = ty.non_null();
        let Some(classifier) = ty.kotlin_class_internal() else {
            return;
        };
        self.add_classifier_requirements(classifier, requirements);
        for argument in ty.type_args() {
            if !argument.is_star_projection() {
                self.add_type_requirements(argument.projection_read_ty(), requirements);
            }
        }
    }

    fn expression_opt_in_requirements(
        &self,
        expression: ExprId,
    ) -> Option<(Span, Vec<UsageRequirement>)> {
        let mut requirements = Vec::new();
        let span = match self.file.expr(expression) {
            Expr::Call { callee, .. } => {
                let span = self.callee_name_span(*callee);
                if let Some(constructor) = self.resolved_constructors.get(&expression) {
                    self.add_reference_availability(constructor.owner(), &mut requirements);
                    self.add_classifier_requirements(constructor.owner(), &mut requirements);
                    match constructor {
                        ResolvedConstructor::Source {
                            stable_declaration, ..
                        } => self.add_declaration_requirements(
                            *stable_declaration,
                            &[],
                            &mut requirements,
                        ),
                        ResolvedConstructor::Plain { member, .. }
                        | ResolvedConstructor::PlainSlots { member, .. } => self
                            .add_declaration_requirements(
                                member.stable_declaration,
                                &member.annotations,
                                &mut requirements,
                            ),
                        ResolvedConstructor::Synthetic { .. } => {}
                    }
                } else {
                    self.add_call_requirements(
                        self.resolved_calls.get(&expression)?,
                        &mut requirements,
                    );
                    self.add_call_type_argument_requirements(expression, &mut requirements);
                }
                span
            }
            Expr::SafeCall { name, args, .. } => {
                if args.is_some() {
                    self.add_call_requirements(
                        self.resolved_calls.get(&expression)?,
                        &mut requirements,
                    );
                    self.add_call_type_argument_requirements(expression, &mut requirements);
                } else {
                    self.add_read_requirements(
                        self.expr_lowers.get(&expression)?,
                        &mut requirements,
                    );
                }
                self.member_name_span(expression, name)
            }
            Expr::Member { name, .. } => {
                self.add_read_requirements(self.expr_lowers.get(&expression)?, &mut requirements);
                self.member_name_span(expression, name)
            }
            Expr::Name(_) => {
                self.add_read_requirements(self.expr_lowers.get(&expression)?, &mut requirements);
                self.span(expression)
            }
            Expr::CallableRef { name, .. } => {
                self.add_reference_requirements(
                    self.expr_lowers.get(&expression)?,
                    &mut requirements,
                );
                let span = self.span(expression);
                Span::new(span.hi.saturating_sub(name.len() as u32), span.hi)
            }
            _ => return None,
        };
        (!requirements.is_empty()).then_some((span, requirements))
    }

    /// A call's type arguments, written or inferred, are used where the callee is named.
    fn add_call_type_argument_requirements(
        &self,
        call: ExprId,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        for &argument in self
            .selected_call_type_arguments(call)
            .into_iter()
            .flatten()
            .flatten()
        {
            self.add_type_requirements(argument, requirements);
        }
    }

    pub(super) fn callee_name_span(&self, callee: ExprId) -> Span {
        match self.file.expr(callee) {
            Expr::Member { name, .. } => self.member_name_span(callee, name),
            _ => self.span(callee),
        }
    }

    fn add_call_requirements(&self, call: &ResolvedCall, requirements: &mut Vec<UsageRequirement>) {
        match call {
            ResolvedCall::Member(selected) => self.add_member_requirements(
                &selected.member,
                Some(selected.receiver),
                requirements,
            ),
            ResolvedCall::Companion(member) => {
                self.add_member_requirements(member, None, requirements)
            }
            ResolvedCall::TopLevel(call) => self.add_callable_requirements(
                &call.callable,
                call.stable_declaration,
                requirements,
            ),
            ResolvedCall::Extension(call) => self.add_callable_requirements(
                &call.callable,
                call.stable_declaration,
                requirements,
            ),
            ResolvedCall::MemberExtension {
                stable_declaration, ..
            } => self.add_declaration_requirements(*stable_declaration, &[], requirements),
            ResolvedCall::LocalFunction(call) => {
                if let Stmt::LocalFun(function) = self.file.stmt(call.stmt_id) {
                    let annotations = function
                        .annotations
                        .iter()
                        .filter_map(|annotation| {
                            self.applied_annotations
                                .get(&(annotation.span.lo, annotation.span.hi))
                                .map(|applied| applied.internal)
                        })
                        .collect::<Vec<_>>();
                    self.add_annotation_requirements(annotations, requirements);
                }
            }
        }
    }

    fn add_read_requirements(
        &self,
        lowering: &ExprLowering,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        match lowering {
            ExprLowering::MemberPropertyRead {
                stable_declaration,
                accessor,
                ..
            } => self.add_declaration_requirements(
                *stable_declaration,
                accessor
                    .as_ref()
                    .map_or(&[][..], |accessor| &accessor.annotations),
                requirements,
            ),
            ExprLowering::TopLevelPropertyGet(access)
            | ExprLowering::ExtensionPropertyGet { access } => self.add_declaration_requirements(
                access.property.stable_declaration,
                &access.property.getter.annotations,
                requirements,
            ),
            ExprLowering::AssociatedPropertyRead {
                stable_declaration, ..
            }
            | ExprLowering::MemberExtensionPropertyRead {
                stable_declaration, ..
            } => self.add_declaration_requirements(*stable_declaration, &[], requirements),
            ExprLowering::SingletonValue(singleton) => {
                self.add_classifier_requirements(singleton.classifier, requirements)
            }
            _ => {}
        }
    }

    fn add_reference_requirements(
        &self,
        lowering: &ExprLowering,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        match lowering {
            ExprLowering::ConstructorRef {
                internal,
                constructor,
                ..
            } => {
                self.add_classifier_requirements(*internal, requirements);
                self.add_declaration_requirements(
                    constructor.stable_declaration,
                    &constructor.annotations,
                    requirements,
                );
            }
            ExprLowering::TopLevelFunctionRef(reference) => self.add_declaration_requirements(
                reference.stable_declaration,
                &reference.target.annotations,
                requirements,
            ),
            ExprLowering::AdaptedRef {
                target,
                stable_declaration,
                ..
            } => self.add_declaration_requirements(
                *stable_declaration,
                &target.annotations,
                requirements,
            ),
            ExprLowering::CallableReference { target, .. }
            | ExprLowering::AdaptedCallableReference { target, .. } => match target {
                CallableReferenceTarget::Classifier(member)
                | CallableReferenceTarget::Member { member, .. } => self
                    .add_declaration_requirements(
                        member.stable_declaration,
                        &member.annotations,
                        requirements,
                    ),
                CallableReferenceTarget::Extension {
                    callable,
                    stable_declaration,
                } => self.add_declaration_requirements(
                    *stable_declaration,
                    &callable.annotations,
                    requirements,
                ),
                CallableReferenceTarget::Property(property) => self.add_declaration_requirements(
                    property.stable_declaration,
                    &property.getter.annotations,
                    requirements,
                ),
                CallableReferenceTarget::TopLevelProperty(property) => self
                    .add_declaration_requirements(
                        property.stable_declaration,
                        &property.getter.annotations,
                        requirements,
                    ),
                CallableReferenceTarget::ClassifierProperty { .. } => {}
            },
            _ => {}
        }
    }

    /// A package-level callable's requirements. A dependency's declared signature names its return
    /// type, its extension receiver, and its value parameters (contexts included).
    fn add_callable_requirements(
        &self,
        callable: &crate::libraries::LibraryCallable,
        stable_declaration: Option<crate::fir::DeclarationId>,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        if self.add_source_or_provider_requirements(
            stable_declaration,
            &callable.annotations,
            requirements,
        ) {
            return;
        }
        for &ty in callable
            .declared_params
            .iter()
            .flatten()
            .chain(&callable.declared_ret)
        {
            self.add_type_requirements(ty, requirements);
        }
    }

    /// [`Self::add_callable_requirements`] for a member. A dependency member's value parameters are
    /// declared types only when no type argument of the dispatch receiver was substituted into
    /// them.
    fn add_member_requirements(
        &self,
        member: &crate::libraries::LibraryMember,
        dispatch: Option<Ty>,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        if self.add_source_or_provider_requirements(
            member.stable_declaration,
            &member.annotations,
            requirements,
        ) {
            return;
        }
        if let Some(ret) = member.declared_ret {
            self.add_type_requirements(ret, requirements);
        }
        let parameters = match &member.generic_sig {
            Some(signature) => signature.receiver.iter().chain(&signature.params),
            None if dispatch.is_none_or(|receiver| receiver.non_null().type_args().is_empty()) => {
                None.iter().chain(&member.params)
            }
            None => return,
        };
        for &ty in parameters {
            self.add_type_requirements(ty, requirements);
        }
    }

    /// A declaration's own requirements and those of its declared signature types, when it is one of
    /// this compilation's declarations: from its published annotations and signature. Returns
    /// whether it was; a dependency declaration contributes only the annotations its provider
    /// recorded, and its caller adds the signature the provider describes.
    fn add_declaration_requirements(
        &self,
        stable_declaration: Option<crate::fir::DeclarationId>,
        provider_annotations: &[TypeName],
        requirements: &mut Vec<UsageRequirement>,
    ) {
        self.add_source_or_provider_requirements(
            stable_declaration,
            provider_annotations,
            requirements,
        );
    }

    fn add_source_or_provider_requirements(
        &self,
        stable_declaration: Option<crate::fir::DeclarationId>,
        provider_annotations: &[TypeName],
        requirements: &mut Vec<UsageRequirement>,
    ) -> bool {
        match stable_declaration.zip(self.resolved_index) {
            Some((declaration, index)) => {
                self.add_annotation_requirements(
                    index.declaration_annotations(declaration).iter().copied(),
                    requirements,
                );
                if let Some(signature) = index.signature(declaration) {
                    for ty in signature.parameters.iter().chain([&signature.result]) {
                        self.add_type_requirements(ty.get(), requirements);
                    }
                }
                true
            }
            None => {
                self.add_annotation_requirements(
                    provider_annotations.iter().copied(),
                    requirements,
                );
                false
            }
        }
    }

    /// A classifier's requirements, then those of each classifier it is nested in.
    fn add_classifier_requirements(
        &self,
        classifier: TypeName,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        let mut current = Some(classifier);
        while let Some(classifier) = current {
            self.with_classifier_applied_annotations(classifier, |annotations| {
                self.add_annotation_requirements(
                    annotations.iter().map(|annotation| annotation.annotation),
                    requirements,
                );
            });
            current = classifier.nested_owner();
        }
    }

    /// What naming `classifier` at a reference requires of the API version (kotlinc's API-version
    /// check). It applies to the written reference itself, never to the types of a declaration's
    /// signature or to a type argument, which is a reference of its own.
    ///
    /// A `@WasExperimental` classifier was usable before its `@SinceKotlin` level under its
    /// markers, so an older API reaches it through those opt-ins instead.
    fn add_reference_availability(
        &self,
        classifier: TypeName,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        let api_version = self.file.language.api_version;
        let mut current = Some(classifier);
        while let Some(classifier) = current {
            self.with_classifier_applied_annotations(classifier, |annotations| {
                let Some(since) = since_kotlin_version(annotations)
                    .filter(|&since| api_version.withholds_declaration(false, None, Some(since)))
                else {
                    return;
                };
                let markers = was_experimental_markers(annotations);
                if markers.is_empty() {
                    let requirement = UsageRequirement::SinceKotlin(since);
                    if !requirements.contains(&requirement) {
                        requirements.push(requirement);
                    }
                } else {
                    self.add_annotation_requirements(markers, requirements);
                }
            });
            current = classifier.nested_owner();
        }
    }

    fn add_annotation_requirements(
        &self,
        annotations: impl IntoIterator<Item = TypeName>,
        requirements: &mut Vec<UsageRequirement>,
    ) {
        for annotation in annotations {
            if let Some(requirement) = self.opt_in_requirement(annotation) {
                let requirement = UsageRequirement::OptIn(requirement);
                if !requirements.contains(&requirement) {
                    requirements.push(requirement);
                }
            }
        }
    }

    /// The requirement an annotation class states with `@RequiresOptIn`, when it is a marker.
    fn opt_in_requirement(&self, annotation: TypeName) -> Option<OptInRequirement> {
        let requires_opt_in = type_name("kotlin/RequiresOptIn");
        self.with_classifier_applied_annotations(annotation, |annotations| {
            let requires = annotations
                .iter()
                .find(|applied| applied.annotation == requires_opt_in)?;
            let mut requirement = OptInRequirement {
                marker: annotation,
                warning: false,
                message: None,
            };
            for (name, value) in &requires.arguments {
                match (name.as_str(), value) {
                    ("level", crate::types::AnnotationValue::Enum(_, entry)) => {
                        requirement.warning = entry == "WARNING";
                    }
                    ("message", crate::types::AnnotationValue::String(message)) => {
                        requirement.message = Some(message.to_lossy());
                    }
                    _ => {}
                }
            }
            Some(requirement)
        })
    }

    /// `visit` over a classifier's annotations with their arguments, borrowed where they are
    /// kept: a current-module classifier's as its declaration published them, a dependency's as
    /// its provider recorded them.
    pub(super) fn with_classifier_applied_annotations<R>(
        &self,
        classifier: TypeName,
        visit: impl FnOnce(&[crate::types::ResolvedAnnotation]) -> R,
    ) -> R {
        let Some(declaration) = self.resolver().classifier(classifier) else {
            return visit(&[]);
        };
        match declaration.stable_declaration.zip(self.resolved_index) {
            Some((stable, index)) => visit(index.declaration_applied_annotations(stable)),
            None => visit(&declaration.annotations),
        }
    }

    /// The markers the compiler arguments opt in to. Each `-opt-in` spelling is only lookup input:
    /// it binds once, from the root package, to a classifier identity.
    fn command_line_opt_ins(&self) -> &[TypeName] {
        self.command_line_opt_ins
            .get_or_init(|| self.bind_command_line_opt_ins().0)
    }

    /// Bind every `-opt-in` marker and report each spelling that names no classifier, as kotlinc
    /// does once per compilation. Every checking unit binds the same arguments; the module-level
    /// sink keeps one copy of each warning.
    pub(super) fn report_unresolved_command_line_opt_ins(&mut self) {
        let (bound, unresolved) = self.bind_command_line_opt_ins();
        for spelling in unresolved {
            self.diags.module_warning(
                crate::diag::names::OPT_IN_REQUIREMENT_MARKER_IS_UNRESOLVED,
                format!(
                "Opt-in requirement marker '{spelling}' is unresolved. Make sure it's present in \
                 the module dependencies."
            ),
            );
        }
        let _ = self.command_line_opt_ins.set(bound);
    }

    fn bind_command_line_opt_ins(&self) -> (Vec<TypeName>, Vec<String>) {
        let resolver = self.resolver();
        let mut bound = Vec::new();
        let mut unresolved = Vec::new();
        for spelling in &self.file.language.opted_in_markers {
            match resolver.fully_qualified_classifier(spelling) {
                Some(marker) => bound.push(marker),
                None => unresolved.push(spelling.clone()),
            }
        }
        (bound, unresolved)
    }

    /// kotlinc accepts `kotlin.ExperimentalCollectionLiteralsApi` wherever `+CollectionLiterals` is
    /// enabled: the feature's own stdlib factories carry that marker.
    fn accepted_by_enabled_feature(&self, marker: TypeName) -> bool {
        self.file.language.unsupported_collection_literals.is_none()
            && marker == type_name("kotlin/ExperimentalCollectionLiteralsApi")
    }

    /// The opt-in requirements of the constructor an enum entry selects, reported at its name. A
    /// pure entry (no written call) only warns until `CheckOptInOnPureEnumEntries` makes it an
    /// error.
    pub(super) fn check_enum_entry_opt_in(
        &mut self,
        name: Span,
        explicit_call: bool,
        constructor: Option<crate::fir::DeclarationId>,
    ) {
        let mut requirements = Vec::new();
        self.add_declaration_requirements(constructor, &[], &mut requirements);
        if !explicit_call && !self.file.language.check_opt_in_on_pure_enum_entries {
            for requirement in &mut requirements {
                if let UsageRequirement::OptIn(requirement) = requirement {
                    requirement.warning = true;
                }
            }
        }
        self.report_opt_in_requirements(name, &requirements);
    }

    /// Report `requirements` at `span`: kotlinc's API-version check runs before its opt-in check,
    /// so every unavailable declaration is reported ahead of the opt-in requirements.
    fn report_opt_in_requirements(&mut self, span: Span, requirements: &[UsageRequirement]) {
        let api_version = self.file.language.api_version;
        for requirement in requirements {
            if let UsageRequirement::SinceKotlin(since) = requirement {
                if *since > api_version
                    && !self.suppresses_diagnostic(crate::diag::names::API_NOT_AVAILABLE.as_str())
                {
                    self.diags.error_named(
                        span,
                        crate::diag::names::API_NOT_AVAILABLE,
                        format!(
                            "this declaration is only available in Kotlin {since} and newer versions and \
                             cannot be used with the specified API version {api_version}."
                        ),
                    );
                }
            }
        }
        for requirement in requirements {
            let UsageRequirement::OptIn(requirement) = requirement else {
                continue;
            };
            // kotlinc's factories: `OPT_IN_USAGE` warns and `OPT_IN_USAGE_ERROR` rejects.
            let name = if requirement.warning {
                crate::diag::names::OPT_IN_USAGE
            } else {
                crate::diag::names::OPT_IN_USAGE_ERROR
            };
            if self.lexically_opted_in(requirement.marker)
                || self.accepted_by_enabled_feature(requirement.marker)
                || self.command_line_opt_ins().contains(&requirement.marker)
                || self.suppresses_diagnostic(name.as_str())
            {
                continue;
            }
            let marker = requirement.marker.kotlin_qualified_name();
            let message =
                match requirement
                    .message
                    .as_deref()
                    .filter(|message| !message.trim().is_empty())
                {
                    Some(message) => message.to_string(),
                    None => format!(
                    "This declaration needs opt-in. Its usage {} be marked with '@{marker}' or \
                     '@OptIn({marker}::class)'",
                    if requirement.warning { "should" } else { "must" },
                ),
                };
            if requirement.warning {
                self.diags.warning_named(span, name, message);
            } else {
                self.diags.error_named(span, name, message);
            }
        }
    }
}

/// The level an `@SinceKotlin("<major>.<minor>")` among `annotations` admits its declaration from.
fn since_kotlin_version(
    annotations: &[crate::types::ResolvedAnnotation],
) -> Option<crate::language_version::LanguageVersion> {
    let since_kotlin = type_name("kotlin/SinceKotlin");
    annotations
        .iter()
        .filter(|annotation| annotation.annotation == since_kotlin)
        .flat_map(|annotation| &annotation.arguments)
        .find_map(|(name, value)| match (name.as_str(), value) {
            ("version", crate::types::AnnotationValue::String(version)) => {
                crate::language_version::LanguageVersion::from_major_minor_text(&version.to_lossy())
            }
            _ => None,
        })
}

/// The marker classes of an `@WasExperimental(markerClass = [...])` among `annotations`.
fn was_experimental_markers(annotations: &[crate::types::ResolvedAnnotation]) -> Vec<TypeName> {
    let was_experimental = type_name("kotlin/WasExperimental");
    annotations
        .iter()
        .filter(|annotation| annotation.annotation == was_experimental)
        .flat_map(|annotation| &annotation.arguments)
        .filter(|(name, _)| name == "markerClass")
        .flat_map(|(_, value)| match value {
            crate::types::AnnotationValue::Array(values) => values.as_slice(),
            single => std::slice::from_ref(single),
        })
        .filter_map(|value| match value {
            crate::types::AnnotationValue::Class(ty) => ty.kotlin_class_internal(),
            _ => None,
        })
        .collect()
}
