//! The lexical policy stack: the policies the annotations around the current checking position
//! open (see [`crate::lexical_policy`]).
//!
//! Policies hold for a declaration, an executable statement or an expression, and nest, so the
//! checker keeps one stack and truncates it when it leaves the annotated element. Each application's
//! policies are resolved once, from the application checked in its owning scope, and every later
//! push of that application consumes the published fact.

use super::annotation_host_kind::AnnotationHostKind;
use super::*;
use crate::compilation_target::CompilationTarget;
pub(crate) use crate::lexical_policy::LexicalPolicy;
use crate::types::PropertyAnnotationSite;

mod serializable_lambda_annotations;
pub(super) use serializable_lambda_annotations::AnnotatedNode;

/// Resolve each source's file annotations once, while Pass 1 still holds their syntax, and publish
/// their policies and checked applications for every later checking unit and backend of that
/// source. The applications' diagnostics belong to the unit that checks them, so this resolution
/// reports none.
pub(crate) fn publish_file_annotations(
    files: &[File],
    symbols: &SymbolTable,
    target: CompilationTarget,
    index: &mut crate::fir::ResolvedModuleIndex,
    diags: &mut DiagSink,
) {
    for (file_index, file) in files.iter().enumerate() {
        if file.file_annotations.is_empty() {
            continue;
        }
        let mut diagnostics = DiagSink::new();
        let mut checker = make_checker_with_index(
            file,
            file_index as u32,
            Some(files),
            symbols,
            CheckerIndexes {
                resolved_index: None,
                active_declarations: None,
                streamed_cache: None,
            },
            &mut diagnostics,
        );
        let policies = checker.file_annotation_policies(&CheckerScope::root());
        let applications = checked_file_applications(&checker);
        check_js_module_vars(&mut checker, target, &applications, &policies, diags);
        if target == CompilationTarget::Jvm
            && applications.iter().any(|application| {
                application.annotation == crate::types::type_name("kotlin/jvm/JvmMultifileClass")
            })
        {
            // A multifile facade forwards to its parts' members, and a field cannot be forwarded.
            for &declaration in &file.decls {
                let Decl::Property(property) = file.decl(declaration) else {
                    continue;
                };
                if let Some(annotation) = checker.resolved_annotation_in_scope(
                    &CheckerScope::root(),
                    &property.annotations,
                    "kotlin/jvm/JvmField",
                ) {
                    diags.set_file(file_index as u32);
                    diags.report_error(
                        Span::new(annotation.at, annotation.span.hi),
                        crate::diagnostic_wording::inapplicable_jvm_field(
                            file.language.reference,
                            crate::diagnostic_wording::InapplicableJvmField::MultifileTopLevelProperty,
                        ),
                    );
                }
            }
        }
        index.publish_file_annotations(
            crate::fir::SourceFileId::from_raw(file_index as u32),
            crate::fir::FileAnnotationFacts {
                served_classes: Vec::new(),
                policies: policies.into(),
                applications,
            },
        );
    }
}

pub(super) fn checked_file_applications(
    checker: &Checker<'_>,
) -> Box<[crate::types::ResolvedAnnotation]> {
    checker
        .file
        .file_annotations
        .iter()
        .filter_map(|(annotation, _)| {
            let key = (annotation.span.lo, annotation.span.hi);
            let applied = checker.applied_annotations.get(&key)?;
            Some(crate::types::ResolvedAnnotation {
                annotation: applied.internal,
                arguments: applied.values.clone(),
                facts: applied.facts,
                written: None,
            })
        })
        .collect()
}

/// JS and Wasm/JS have different admissible file annotations for mutable imports. Check their
/// resolved identities while the annotation publication pass still has every property header.
fn check_js_module_vars(
    checker: &mut Checker<'_>,
    target: CompilationTarget,
    applications: &[crate::types::ResolvedAnnotation],
    file_policies: &[LexicalPolicy],
    diags: &mut DiagSink,
) {
    let file = checker.file;
    let Some(warning) = &file.language.js_module_var_warning else {
        return;
    };
    let has = |annotation| {
        let annotation = crate::types::type_name(annotation);
        applications
            .iter()
            .any(|applied| applied.annotation == annotation)
    };
    let message = match target {
        CompilationTarget::Js if has("kotlin/js/JsModule") || has("kotlin/js/JsNonModule") => {
            "'var' declarations are prohibited in files annotated with '@JsModule' or \
             '@JsNonModule'. Use 'val' instead."
        }
        CompilationTarget::WasmJs if has("kotlin/js/JsModule") && !has("kotlin/js/JsQualifier") => {
            "'var' declarations are prohibited in files annotated with '@JsModule' without \
             '@JsQualifier'. Instead, use 'val' or add '@JsQualifier'."
        }
        _ => return,
    };
    let forbidden = file.language.prohibit_var_in_js_module_file;
    let (name, message) = if forbidden {
        (
            crate::diag::names::JS_MODULE_PROHIBITED_ON_VAR_IN_MODULE_FILE_ERROR,
            message.to_owned(),
        )
    } else {
        (
            crate::diag::names::JS_MODULE_PROHIBITED_ON_VAR_IN_MODULE_FILE_WARNING,
            warning.message(message),
        )
    };
    let depth = checker.active_lexical_policies.len();
    checker
        .active_lexical_policies
        .extend_from_slice(file_policies);
    for &declaration in &file.decls {
        let Decl::Property(property) = file.decl(declaration) else {
            continue;
        };
        if !property.is_var || property.is_companion_block_member {
            continue;
        }
        let property_depth = checker.push_declaration_policies(
            &CheckerScope::root(),
            &property.annotations,
            &property.annotation_args,
        );
        if !checker.suppresses_diagnostic(name.as_str()) {
            diags.set_file(checker.file_index);
            let span = Span::new(property.span.lo, property.span.lo + 3);
            if forbidden {
                diags.error_named(span, name, message.clone());
            } else {
                diags.warning_named(span, name, message.clone());
            }
        }
        checker.active_lexical_policies.truncate(property_depth);
    }
    checker.active_lexical_policies.truncate(depth);
}

impl Checker<'_> {
    pub(super) fn suppresses_diagnostic(&self, name: &str) -> bool {
        self.active_lexical_policies.iter().rev().any(
            |policy| matches!(policy, LexicalPolicy::Suppress(suppressed) if suppressed == name),
        )
    }

    pub(super) fn visibility_access_suppressed(&self) -> bool {
        self.suppresses_diagnostic("INVISIBLE_REFERENCE")
            || self.suppresses_diagnostic("INVISIBLE_MEMBER")
    }

    /// Whether an enclosing element accepts the opt-in requirement of `marker`.
    pub(super) fn lexically_opted_in(&self, marker: TypeName) -> bool {
        self.active_lexical_policies
            .contains(&LexicalPolicy::OptIn(marker))
    }

    /// Open the policies of a declaration's annotations. Returns the depth to truncate back to.
    /// Open the policies of the type-use annotations written on the type reference starting at
    /// `start` (`: @Suppress("DEPRECATION_ERROR") Old(...)`).
    pub(super) fn push_type_use_policies(&mut self, scope: &CheckerScope<'_>, start: u32) -> usize {
        let Some(annotations) = self.file.type_annotations.get(&start).cloned() else {
            return self.active_lexical_policies.len();
        };
        let arguments = annotations
            .iter()
            .map(|annotation| {
                self.file
                    .type_annotation_arguments
                    .get(&(annotation.span.lo, annotation.span.hi))
                    .cloned()
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        self.push_declaration_policies(scope, &annotations, &arguments)
    }

    pub(super) fn push_declaration_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[AnnotationRef],
        arguments: &[Vec<ExprId>],
    ) -> usize {
        self.push_selected_declaration_policies(scope, annotations, arguments, &|_| true)
    }

    /// Run `operation` inside the policies of `parameter`'s annotations, then close them. They
    /// hold for everything written in its declaration: its type reference and its default value.
    pub(super) fn with_parameter_policies<R>(
        &mut self,
        scope: &CheckerScope<'_>,
        parameter: super::parameter_defaults::DeclaredParameter<'_>,
        operation: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let depth = self.push_parameter_policies(scope, parameter);
        let result = operation(self);
        self.active_lexical_policies.truncate(depth);
        result
    }

    /// Open the policies of `parameter`'s annotations. Returns the depth to truncate back to.
    pub(super) fn push_parameter_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        parameter: super::parameter_defaults::DeclaredParameter<'_>,
    ) -> usize {
        self.push_selected_declaration_policies(
            scope,
            parameter.annotations,
            parameter.annotation_args,
            &|annotation| {
                super::parameter_defaults::DeclaredParameter::accepts_use_site(
                    annotation.property_site,
                )
            },
        )
    }

    /// [`Self::push_declaration_policies`] for only the applications `include` selects. An
    /// application it excludes is never checked here, so it can neither bind nor publish.
    pub(super) fn push_selected_declaration_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[AnnotationRef],
        arguments: &[Vec<ExprId>],
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) -> usize {
        let depth = self.active_lexical_policies.len();
        for (annotation, arguments) in annotations.iter().zip(arguments) {
            if !include(annotation) {
                continue;
            }
            let policies = self.application_policies(scope, annotation, arguments);
            self.active_lexical_policies
                .extend(policies.iter().cloned());
        }
        depth
    }

    /// Open a property's declaration policies: those of the applications written for the property
    /// itself. A use-site application (`@get:OptIn(M::class)`) covers only its site, which the
    /// accessor opens ([`Self::push_accessor_policies`]). Returns the depth to truncate back to.
    pub(super) fn push_property_declaration_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[AnnotationRef],
        arguments: &[Vec<ExprId>],
    ) -> usize {
        self.push_selected_declaration_policies(scope, annotations, arguments, &|annotation| {
            property_declaration_site(annotation)
        })
    }

    /// Open the policies of one accessor of `property`: the property's applications written for
    /// that accessor's use-site (`@get:`, `@set:`) and the accessor's own (`@A get()`), resolved
    /// in the scope of the property's annotations. The property's declaration policies are
    /// already open. Returns the depth to truncate back to.
    pub(super) fn push_accessor_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        site: PropertyAnnotationSite,
    ) -> usize {
        self.push_selected_accessor_policies(scope, property, site, &|_| true)
    }

    pub(super) fn push_selected_accessor_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        property: &PropDecl,
        site: PropertyAnnotationSite,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) -> usize {
        let depth = self.active_lexical_policies.len();
        for (annotation, arguments) in property.annotations.iter().zip(&property.annotation_args) {
            if annotation.property_site == Some(site) && include(annotation) {
                let policies = self.application_policies(scope, annotation, arguments);
                self.active_lexical_policies
                    .extend(policies.iter().cloned());
            }
        }
        let accessor = match site {
            PropertyAnnotationSite::Getter => &property.getter_annotations[..],
            PropertyAnnotationSite::Setter => property
                .setter
                .as_ref()
                .map_or(&[][..], |setter| &setter.annotations[..]),
            PropertyAnnotationSite::SetterParameter => property
                .setter
                .as_ref()
                .map_or(&[][..], |setter| &setter.param_annotations[..]),
            _ => &[],
        };
        for entry in accessor.iter().filter(|entry| include(&entry.annotation)) {
            let policies = self.application_policies(scope, &entry.annotation, &entry.arguments);
            self.active_lexical_policies
                .extend(policies.iter().cloned());
        }
        depth
    }

    /// The policies one annotation application opens, resolved once per application. The
    /// application is checked in `scope`, its owning scope, and its policies come from that check:
    /// the identity it bound and the classes and strings its arguments folded to. The check's own
    /// diagnostics belong to the element's ordinary application check, which runs inside these
    /// policies, so they are not reported here.
    fn application_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        annotation: &AnnotationRef,
        arguments: &[ExprId],
    ) -> std::rc::Rc<[LexicalPolicy]> {
        let key = (annotation.span.lo, annotation.span.hi);
        if let Some(policies) = self.lexical_policy_facts.get(&key) {
            return policies.clone();
        }
        let diagnostics = self.diags.diags.len();
        let classifier_uses = self.applied_annotations.classifier_uses.len();
        let discovering = self.applied_annotations.repeated.begin_discovery();
        let policies: std::rc::Rc<[LexicalPolicy]> = if annotation.property_site.is_some() {
            // A use-site application is validated and published by its property's host check;
            // its policies need only the identity and values it binds here.
            self.use_site_application_values(scope, annotation, arguments)
                .map(|(identity, values)| LexicalPolicy::of_application(identity, &values))
        } else {
            self.check_annotation_application(scope, annotation, arguments)
                .map(|identity| {
                    let values = self
                        .applied_annotations
                        .get(&key)
                        .map_or(&[][..], |applied| applied.values.as_slice());
                    LexicalPolicy::of_application(identity, values)
                })
        }
        .unwrap_or_default()
        .into();
        self.applied_annotations.repeated.end_discovery(discovering);
        self.diags.diags.truncate(diagnostics);
        // Discovery opens policies one at a time. The ordinary application check records uses
        // with every policy for the declaration already active.
        self.applied_annotations
            .classifier_uses
            .truncate(classifier_uses);
        self.lexical_policy_facts.insert(key, policies.clone());
        policies
    }

    /// Open the policies of the classifiers whose bodies declare `classifier`, outermost first. A
    /// nested classifier is published beside its owners, so it is checked outside their
    /// declaration policies unless they are reopened here.
    pub(super) fn push_classifier_owner_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        classifier: DeclId,
    ) -> usize {
        let depth = self.active_lexical_policies.len();
        let mut owners = Vec::new();
        let mut current = classifier;
        while let Some(owner) = self.file.hoisted_classifier_owner(current) {
            owners.push(owner);
            current = owner;
        }
        for owner in owners.into_iter().rev() {
            if let Decl::Class(class) = self.file.decl(owner) {
                let (annotations, arguments) =
                    (class.annotations.clone(), class.annotation_args.clone());
                self.push_declaration_policies(scope, &annotations, &arguments);
            }
        }
        depth
    }

    /// Open the policies of the annotations written on statement `statement`, and check those
    /// applications inside them.
    pub(super) fn push_statement_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
    ) -> usize {
        let depth = self.active_lexical_policies.len();
        if let Some(annotations) = self.file.statement_annotations.get(&statement).cloned() {
            // A variable declaration is a local variable; an assignment, loop or other statement is
            // an expression. A local function, class or alias carries its own declaration check.
            let target = match self.file.stmt(statement) {
                Stmt::Local { .. }
                | Stmt::LocalLateinit { .. }
                | Stmt::LocalDelegate { .. }
                | Stmt::Destructure { .. } => AnnotationHostKind::LocalVariable,
                Stmt::LocalFun(_) | Stmt::LocalClass(_) | Stmt::LocalTypeAlias(_) => {
                    AnnotationHostKind::LocalDeclaration
                }
                _ => AnnotationHostKind::Expression,
            };
            self.open_use_site_policies(
                scope,
                &annotations,
                target,
                AnnotatedNode::Statement(statement),
            );
        }
        depth
    }

    /// Open the policies of the annotations written on expression `expression`, and check those
    /// applications inside them.
    pub(super) fn push_expression_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> usize {
        let depth = self.active_lexical_policies.len();
        if let Some(annotations) = self.file.expression_annotations.get(&expression).cloned() {
            let host = match self.file.expr(expression) {
                Expr::Lambda { .. } => AnnotationHostKind::AnonymousFunction,
                _ if self.file.anonymous_object_classes.contains_key(&expression) => {
                    AnnotationHostKind::ObjectLiteral
                }
                _ => AnnotationHostKind::Expression,
            };
            self.open_use_site_policies(
                scope,
                &annotations,
                host,
                AnnotatedNode::Expression(expression),
            );
        }
        depth
    }

    /// kotlinc's NON_SOURCE_ANNOTATION_ON_INLINED_LAMBDA_EXPRESSION: lambda `lambda` is an inlined
    /// argument, which has no function to keep an annotation on, so only a source annotation may be
    /// written on it.
    pub(super) fn check_inlined_lambda_annotations(&mut self, lambda: ExprId) {
        let name = crate::diag::names::NON_SOURCE_ANNOTATION_ON_INLINED_LAMBDA_EXPRESSION;
        let Some(annotations) = self.file.expression_annotations.get(&lambda).cloned() else {
            return;
        };
        // The lambda's own `@Suppress` applies to the annotations written on it.
        let depth = self.active_lexical_policies.len();
        if let Some(opened) = self.written_lambda_policies.get(&lambda).cloned() {
            self.active_lexical_policies.extend(opened);
        }
        let suppressed = self.suppresses_diagnostic(name.as_str());
        self.active_lexical_policies.truncate(depth);
        for written in &annotations {
            let annotation = &written.annotation;
            // The feature's error is a diagnostic of its own, not the retention one suppressed here.
            self.check_serializable_lambda_annotation_on_inlined(annotation);
            if suppressed {
                continue;
            }
            let retained = self
                .applied_annotations
                .get(&(annotation.span.lo, annotation.span.hi))
                .is_some_and(|applied| {
                    applied.retention != crate::types::AnnotationRetention::Source
                });
            if retained {
                self.diags.error_named(
                    Span::new(annotation.at, annotation.application_end),
                    name,
                    "The lambda expression here is an inlined argument, so this annotation cannot be stored anywhere.",
                );
            }
        }
    }

    /// kotlinc's JVM_SERIALIZABLE_LAMBDA_ON_INLINED_FUNCTION_LITERALS: `@JvmSerializableLambda` asks
    /// for a serializable lambda class, which an inlined function literal does not have.
    fn check_serializable_lambda_annotation_on_inlined(&mut self, annotation: &AnnotationRef) {
        let is_serializable_lambda = self.is_serializable_lambda_annotation(annotation);
        if !is_serializable_lambda {
            return;
        }
        self.report_feature_deprecation(
            Span::new(annotation.at, annotation.application_end),
            self.file
                .language
                .jvm_serializable_lambda_on_inlined_literals
                .clone(),
            DeprecationNames {
                error: crate::diag::names::JVM_SERIALIZABLE_LAMBDA_ON_INLINED_FUNCTION_LITERALS_ERROR,
                warning:
                    crate::diag::names::JVM_SERIALIZABLE_LAMBDA_ON_INLINED_FUNCTION_LITERALS_WARNING,
            },
            crate::diagnostic_wording::JVM_SERIALIZABLE_LAMBDA_ON_INLINED_MESSAGE,
        );
    }

    /// Check lambda `e` under the annotations written on it (`@Ann { … }`, `f @Ann { … }`): they
    /// apply to it as to any expression, once its inputs are fixed and the check is the final one.
    pub(super) fn check_lambda_under_written_annotations(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        shape: LambdaShape<'_>,
        label: Option<&str>,
        mode: LambdaCheckMode,
        open_input: bool,
    ) -> Ty {
        let depth = (!open_input).then(|| self.push_expression_policies(scope, e));
        if let Some(depth) = depth {
            let opened = self.active_lexical_policies[depth..].to_vec();
            if opened.is_empty() {
                self.written_lambda_policies.remove(&e);
            } else {
                self.written_lambda_policies.insert(e, opened);
            }
        }
        let checked = self.check_lambda_with_implicit_receivers_and_return_labeled_now(
            scope, e, shape, label, mode,
        );
        if depth.is_some() {
            self.check_lambda_rules(scope, e, checked);
        }
        if let Some(depth) = depth {
            self.active_lexical_policies.truncate(depth);
        }
        checked
    }

    /// Open the policies of the file annotations (`@file:OptIn(Marker::class)`,
    /// `@file:Suppress("NAME")`) for the whole checking unit. A bounded unit reparses only its own
    /// declaration, so it seeds them from the fact Pass 1 published for its source.
    pub(super) fn push_file_policies(&mut self, policies: &[LexicalPolicy]) {
        self.active_lexical_policies
            .extend(policies.iter().cloned());
    }

    /// The policies of every file annotation, resolved in the file scope.
    pub(super) fn file_annotation_policies(
        &mut self,
        scope: &CheckerScope<'_>,
    ) -> Vec<LexicalPolicy> {
        let applications = self.file.file_annotations.clone();
        applications
            .iter()
            .flat_map(|(annotation, arguments)| {
                self.application_policies(scope, annotation, arguments)
                    .to_vec()
            })
            .collect()
    }

    fn open_use_site_policies(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[UseSiteAnnotation],
        declaration_target: AnnotationHostKind,
        annotated: AnnotatedNode,
    ) {
        for annotation in annotations {
            let policies =
                self.application_policies(scope, &annotation.annotation, &annotation.arguments);
            self.active_lexical_policies
                .extend(policies.iter().cloned());
        }
        for annotation in annotations {
            if self.is_serializable_lambda_annotation(&annotation.annotation)
                && !self.check_serializable_lambda_target(
                    &annotation.annotation,
                    annotated,
                    declaration_target,
                )
            {
                continue;
            }
            self.check_non_property_annotation_application(
                scope,
                &annotation.annotation,
                &annotation.arguments,
                declaration_target,
            );
        }
    }

    pub(super) fn check_non_property_annotation_applications_in_declaration_scope(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[AnnotationRef],
        arguments: &[Vec<ExprId>],
        declaration_target: AnnotationHostKind,
    ) {
        self.check_selected_non_property_annotation_applications_in_declaration_scope(
            scope,
            annotations,
            arguments,
            declaration_target,
            &|_| true,
        );
    }

    /// Check the applications `include` selects under their own declaration policies. An
    /// application it excludes opens no policy and is not checked.
    pub(super) fn check_selected_non_property_annotation_applications_in_declaration_scope(
        &mut self,
        scope: &CheckerScope<'_>,
        annotations: &[AnnotationRef],
        arguments: &[Vec<ExprId>],
        declaration_target: AnnotationHostKind,
        include: &dyn Fn(&AnnotationRef) -> bool,
    ) {
        let policy_depth =
            self.push_selected_declaration_policies(scope, annotations, arguments, include);
        for (annotation, arguments) in annotations.iter().zip(arguments) {
            if !include(annotation) {
                continue;
            }
            self.check_non_property_annotation_application(
                scope,
                annotation,
                arguments,
                declaration_target,
            );
        }
        self.active_lexical_policies.truncate(policy_depth);
    }
}

/// Whether `annotation` is written for the property declaration itself rather than one of its
/// use-sites.
pub(super) fn property_declaration_site(annotation: &AnnotationRef) -> bool {
    matches!(
        annotation.property_site,
        None | Some(PropertyAnnotationSite::Property)
    )
}
