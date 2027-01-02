//! Parameter-default checking in declaration order.
//!
//! Defaults share type checking and left-to-right parameter initialization across callable kinds.
//! Every parameter identity is in scope throughout the default list, but the current and later
//! parameters are uninitialized until their declaration point has been crossed.
//!
//! A parameter's annotations are the suppression scope of its whole declaration, as kotlinc's
//! `@Suppress` on any enclosing element: its type reference and its default are checked inside
//! their policies.

mod version_validation;

use std::cmp::Ordering;
use std::rc::Rc;

use krusty_core::maven_version::ComparableVersion;

use super::{Checker, CheckerScope, ConstructorHeader, PlatformNarrowing, ScopeKind};
use crate::ast::{AnnotationRef, ExprId};
use crate::diag::{names::INVALID_DEFAULT_VALUE_DEPENDENCY, Span};
use crate::fir::{DeclarationId, DeclarationKind};
use crate::fx_hash::{HashMap, HashSet};
use crate::types::{AnnotationValue, Ty, TyKind};

pub(super) const INTRODUCED_AT: &str = "kotlin/IntroducedAt";

#[derive(Default)]
pub(super) struct DefaultParameterChecks {
    uninitialized: HashMap<u32, String>,
    active_versions: Vec<ActiveDefaultVersion>,
    reported_version_reads: HashSet<ExprId>,
}

struct ActiveDefaultVersion {
    parameters: Rc<[Option<VersionedParameter>]>,
    position: usize,
}

struct VersionedParameter {
    identity: Option<u32>,
    annotation: Span,
    spelling: String,
    version: ComparableVersion,
}

impl ActiveDefaultVersion {
    fn invalid_dependency(&self, identity: u32) -> Option<(&str, &str)> {
        let referenced = self
            .parameters
            .iter()
            .flatten()
            .find(|parameter| parameter.identity == Some(identity))?;
        let current = self.parameters[self.position].as_ref();
        current
            .is_none_or(|current| {
                referenced.version.cmp_as_kotlinc(&current.version) == Ordering::Greater
            })
            .then(|| {
                (
                    referenced.spelling.as_str(),
                    current.map_or("initial version", |parameter| parameter.spelling.as_str()),
                )
            })
    }
}

fn version_argument(arguments: &[(String, AnnotationValue)]) -> Option<&str> {
    arguments
        .iter()
        .find_map(|(name, value)| match (name.as_str(), value) {
            ("version", AnnotationValue::String(value)) => value.as_str(),
            _ => None,
        })
}

#[derive(Clone, Copy)]
pub(super) enum ParameterDefaultFlow<'a> {
    Function(&'a crate::ast::FunDecl),
    Member(&'a crate::ast::FunDecl),
    LocalFunction(&'a crate::ast::FunDecl),
    Constructor {
        annotation: Option<crate::diag::Span>,
    },
}

/// One declared parameter: its identity, its default, and the annotations written on it, whose
/// policies (`@Suppress`) hold for its whole declaration, type reference and default included.
#[derive(Clone, Copy)]
pub(super) struct DeclaredParameter<'p> {
    pub(super) name: &'p str,
    pub(super) default: Option<ExprId>,
    is_vararg: bool,
    pub(super) declaration: crate::diag::Span,
    pub(super) name_span: Option<crate::diag::Span>,
    pub(super) annotations: &'p [AnnotationRef],
    pub(super) annotation_args: &'p [Vec<ExprId>],
}

impl DeclaredParameter<'_> {
    /// Whether a checked application belongs to the parameter itself, including `@param:` on a
    /// constructor property. Explicit accessor and field sites have their own lexical policies.
    pub(super) fn accepts_use_site(site: Option<crate::types::PropertyAnnotationSite>) -> bool {
        matches!(
            site,
            None | Some(crate::types::PropertyAnnotationSite::ValueParameter)
        )
    }
}

impl<'p> From<&'p crate::ast::Param> for DeclaredParameter<'p> {
    fn from(parameter: &'p crate::ast::Param) -> Self {
        Self {
            name: &parameter.name,
            default: parameter.default,
            is_vararg: parameter.is_vararg,
            declaration: parameter.span,
            name_span: parameter.name_span,
            annotations: &parameter.annotations,
            annotation_args: &parameter.annotation_args,
        }
    }
}

impl<'p> From<&'p crate::ast::PropParam> for DeclaredParameter<'p> {
    fn from(parameter: &'p crate::ast::PropParam) -> Self {
        Self {
            name: &parameter.name,
            default: parameter.default,
            is_vararg: parameter.is_vararg,
            declaration: parameter.declaration_span,
            name_span: (!parameter.is_script_parameter).then_some(parameter.span),
            annotations: &parameter.annotations,
            annotation_args: &parameter.annotation_args,
        }
    }
}

impl ParameterDefaultFlow<'_> {
    pub(super) fn primary_constructor(class: &crate::ast::ClassDecl) -> Self {
        Self::Constructor {
            annotation: class.is_annotation().then_some(
                class
                    .primary_constructor_signature_span
                    .unwrap_or(class.name_span),
            ),
        }
    }

    fn checks_definite_assignment(self) -> bool {
        matches!(self, Self::Constructor { .. })
    }
}

impl Checker<'_> {
    fn expect_default_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        expected: Ty,
    ) {
        let has_receiver =
            matches!(expected.kind(), TyKind::Fun(function) if function.has_receiver);
        // An annotation array literal default takes its declared parameter's element type, as the
        // annotation slot it fills does; it has no type of its own from its elements.
        let actual = self
            .annotation_array_declaration_context(scope, expression, expected)
            .unwrap_or_else(|| {
                // A default is checked against its parameter's declared type.
                self.expected_provenance.declared = true;
                let checked =
                    self.check_expected_operand(scope, expression, expected, has_receiver, None);
                self.expected_provenance.declared = false;
                checked
            });
        let actual =
            self.recorded_expression_type_for_expected(scope, expression, actual, expected);
        // A default fills its parameter. A platform result committed to a parameter that rejects
        // null is guarded in the `$default` method, the same transition a call argument guards.
        if !expected.upper_bound_admits_null() {
            self.narrow_platform_value(expected, expression, PlatformNarrowing::Argument);
        }
        self.expect_assignable(
            expected,
            actual,
            self.value_diagnostic_span(expression, actual),
            "default argument",
        );
    }

    /// The declared value types of a local function's `parameters`, each type reference resolved
    /// in `types` under its parameter's own policies, whose annotations resolve in `annotations`.
    pub(super) fn local_parameter_types(
        &mut self,
        annotations: &CheckerScope<'_>,
        types: &CheckerScope<'_>,
        parameters: &[crate::ast::Param],
    ) -> Vec<Ty> {
        parameters
            .iter()
            .map(|parameter| {
                self.with_parameter_policies(annotations, parameter.into(), |checker| {
                    super::semantic_value_parameter_ty(
                        checker.type_ref_ty(types, &parameter.ty),
                        parameter.is_vararg,
                    )
                })
            })
            .collect()
    }

    /// A function selected as an override inherits its default arguments from the supertype.
    pub(super) fn check_override_default_values(
        &mut self,
        scope: &CheckerScope<'_>,
        function: &crate::ast::FunDecl,
    ) {
        if function
            .params
            .iter()
            .all(|parameter| parameter.default.is_none())
        {
            return;
        }
        let depth =
            self.push_declaration_policies(scope, &function.annotations, &function.annotation_args);
        for parameter in &function.params {
            if let Some(default) = parameter.default {
                self.with_parameter_policies(scope, parameter.into(), |checker| {
                    let diagnostic = crate::diag::names::DEFAULT_VALUE_NOT_ALLOWED_IN_OVERRIDE;
                    if checker.suppresses_diagnostic(diagnostic.as_str()) {
                        return;
                    }
                    checker.diags.error_named(
                        checker.span(default),
                        diagnostic,
                        "An overriding function is not allowed to specify default values for its parameters.",
                    );
                });
            }
        }
        self.active_lexical_policies.truncate(depth);
    }

    /// Check one callable's defaults in declaration order. All parameter identities shadow outer
    /// values from the beginning of the list, while reads or writes before a parameter's own
    /// declaration point report that exact parameter as uninitialized.
    pub(super) fn check_parameter_defaults<'p>(
        &mut self,
        scope: &CheckerScope<'_>,
        parameters: impl ExactSizeIterator<Item = DeclaredParameter<'p>>,
        parameter_types: &[Ty],
        declaration: Option<DeclarationId>,
        flow: ParameterDefaultFlow<'_>,
    ) {
        assert_eq!(
            parameters.len(),
            parameter_types.len(),
            "checked parameter declarations and semantic types must stay aligned"
        );
        let parameters = parameters.collect::<Vec<_>>();
        for (parameter, &ty) in parameters.iter().zip(parameter_types) {
            if let Some(span) = parameter.name_span {
                self.checked_parameter_types.insert(span, ty);
            }
        }
        let identities = parameters
            .iter()
            .zip(parameter_types)
            .map(
                |(
                    &DeclaredParameter {
                        name, declaration, ..
                    },
                    &ty,
                )| {
                    (name != "_").then(|| {
                        let identity = self.declare(scope, name, ty, false);
                        self.record_lexical_declaration(
                            scope,
                            name,
                            super::lexical_bindings::LexicalValueRole::Parameter(declaration),
                        );
                        self.default_parameter_checks
                            .uninitialized
                            .insert(identity, name.to_string());
                        identity
                    })
                },
            )
            .collect::<Vec<_>>();
        let mut versions = parameters
            .iter()
            .zip(&identities)
            .enumerate()
            .map(|(position, (&parameter, &identity))| {
                let (spelling, annotation) =
                    self.parameter_version(scope, declaration, position, parameter)?;
                let version = ComparableVersion::new(&spelling);
                Some(VersionedParameter {
                    identity,
                    annotation,
                    spelling,
                    version,
                })
            })
            .collect::<Vec<_>>();
        let has_versions = versions.iter().any(Option::is_some);
        let invalid_owner = has_versions
            && !self.signature_defaults_only
            && (self.check_introduced_parameter_owner(declaration, flow)
                || self.check_introduced_value_class_constructor(
                    scope,
                    declaration,
                    flow,
                    &parameters,
                    &versions,
                ));
        self.exclude_versioned_context_parameters(scope, flow, &parameters, &mut versions);
        let has_value_versions = versions.iter().any(Option::is_some);
        if has_value_versions && !invalid_owner && !self.signature_defaults_only {
            self.check_introduced_parameter_layout(
                scope,
                declaration,
                &parameters,
                parameter_types,
                &versions,
            );
        }
        let versions: Option<Rc<[Option<VersionedParameter>]>> =
            (has_value_versions && !invalid_owner).then(|| versions.into());
        for (position, ((parameter, &ty), identity)) in parameters
            .into_iter()
            .zip(parameter_types)
            .zip(identities)
            .enumerate()
        {
            if let Some(default) = parameter.default {
                self.with_scoped_capture_identities(|checker| {
                    let policy_depth = checker.push_declaration_policies(
                        scope,
                        parameter.annotations,
                        parameter.annotation_args,
                    );
                    if checker.signature_defaults_only {
                        checker.signature_default_expression_depth += 1;
                    }
                    let active_versions = &mut checker.default_parameter_checks.active_versions;
                    let version_depth = active_versions.len();
                    if let Some(versions) = &versions {
                        active_versions.push(ActiveDefaultVersion {
                            parameters: versions.clone(),
                            position,
                        });
                    }
                    // A default runs only for an omitted argument, so nothing it proves
                    // reaches the parameters after it.
                    let default_scope = scope.child(ScopeKind::Block);
                    checker.expect_default_argument(&default_scope, default, ty);
                    if matches!(
                        flow,
                        ParameterDefaultFlow::Constructor {
                            annotation: Some(_)
                        }
                    ) {
                        checker.check_annotation_parameter_default_constness(default);
                        // Scalar annotation defaults are evaluated in the checked constant context.
                        // Publish the result where checked FIR already reads folded constant roots,
                        // before codegen or constructor-call defaults consume the same expression.
                        if let Some(constant) =
                            super::constant_evaluation::checked_constant_expression(
                                checker.checked_constant_context(),
                                default,
                                ty,
                            )
                        {
                            checker.resolved_constants.insert(default, constant);
                        }
                    }
                    checker
                        .default_parameter_checks
                        .active_versions
                        .truncate(version_depth);
                    if flow.checks_definite_assignment() {
                        checker.finish_executable_root(default);
                    }
                    if checker.signature_defaults_only {
                        checker.signature_default_expression_depth -= 1;
                    }
                    checker.active_lexical_policies.truncate(policy_depth);
                });
            }
            if let Some(identity) = identity {
                self.default_parameter_checks
                    .uninitialized
                    .remove(&identity);
            }
        }
    }

    pub(super) fn check_primary_constructor_defaults(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &crate::ast::ClassDecl,
        parameter_types: &[Ty],
        class_declaration: Option<DeclarationId>,
    ) {
        let constructor_suppression_depth = self.active_lexical_policies.len();
        if let Some(annotations) = class.primary_ctor_annotations.as_deref() {
            self.push_declaration_policies(scope, annotations, &class.primary_ctor_annotation_args);
        }
        let defaults_scope = scope.child(ScopeKind::Block);
        let scope = &defaults_scope;
        self.with_scoped_capture_identities(|checker| {
            checker.with_this_unavailable(ConstructorHeader::Primary, |checker| {
                checker.check_parameter_defaults(
                    scope,
                    class.props.iter().map(DeclaredParameter::from),
                    parameter_types,
                    checker.default_constructor_declaration(class_declaration, None),
                    ParameterDefaultFlow::primary_constructor(class),
                );
            });
        });
        self.active_lexical_policies
            .truncate(constructor_suppression_depth);
    }

    pub(super) fn check_secondary_constructor_defaults(
        &mut self,
        scope: &CheckerScope<'_>,
        class: &crate::ast::ClassDecl,
        index: usize,
        parameter_types: &[Ty],
        class_declaration: Option<DeclarationId>,
    ) {
        let constructor = &class.secondary_ctors[index];
        // Defaults have no dispatch receiver and see preceding parameters in declaration order.
        self.with_this_unavailable(ConstructorHeader::Secondary, |checker| {
            let context_count = parameter_types
                .len()
                .saturating_sub(constructor.params.len());
            checker.check_parameter_defaults(
                scope,
                constructor.params.iter().map(DeclaredParameter::from),
                &parameter_types[context_count..],
                checker.default_constructor_declaration(class_declaration, Some(index)),
                ParameterDefaultFlow::Constructor {
                    annotation: class.is_annotation().then_some(constructor.signature_span),
                },
            );
        });
    }

    pub(super) fn default_constructor_declaration(
        &self,
        class: Option<DeclarationId>,
        secondary: Option<usize>,
    ) -> Option<DeclarationId> {
        let sibling = u32::try_from(secondary.map_or(0, |index| index + 1)).ok()?;
        self.resolved_index?
            .owned_declaration(class?, DeclarationKind::Constructor, sibling)
    }

    fn parameter_version(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: Option<DeclarationId>,
        position: usize,
        parameter: DeclaredParameter<'_>,
    ) -> Option<(String, Span)> {
        let (annotation, arguments) = parameter
            .annotations
            .iter()
            .zip(parameter.annotation_args)
            .find(|(annotation, _)| {
                DeclaredParameter::accepts_use_site(annotation.property_site)
                    && self
                        .annotation_identity_in_scope(scope, annotation)
                        .is_some_and(|resolved| resolved.matches(INTRODUCED_AT))
            })?;
        let span = Span::new(annotation.at, annotation.application_end);
        if let Some((index, declaration)) = self.resolved_index.zip(declaration) {
            let position = u32::try_from(position).ok()?;
            if let Some(version) = index
                .parameter_applied_annotations(declaration, position)
                .iter()
                .find(|applied| {
                    applied.annotation.matches(INTRODUCED_AT)
                        && applied
                            .written
                            .as_ref()
                            .and_then(|written| written.use_site)
                            == annotation.property_site
                })
                .and_then(|applied| version_argument(&applied.arguments))
            {
                return Some((version.to_owned(), span));
            }
        }
        // Body-local parameters can be checked before their applications have been published.
        let diagnostic_count = self.diags.diags.len();
        let application = self.use_site_application_values(scope, annotation, arguments);
        self.diags.diags.truncate(diagnostic_count);
        let (_, arguments) = application?;
        version_argument(&arguments).map(|version| (version.to_owned(), span))
    }

    fn check_versioned_default_parameter_read(&mut self, expression: ExprId, flow_identity: u32) {
        let invalid = self
            .default_parameter_checks
            .active_versions
            .iter()
            .rev()
            .find_map(|active| active.invalid_dependency(flow_identity));
        if let Some((referenced, current)) = invalid {
            if !self.suppresses_diagnostic(INVALID_DEFAULT_VALUE_DEPENDENCY.as_str())
                && self
                    .default_parameter_checks
                    .reported_version_reads
                    .insert(expression)
            {
                let message = format!("Parameter with version '{referenced}' is used in the default value of a parameter with a lower version '{current}'.");
                self.diags.error_named(
                    self.span(expression),
                    INVALID_DEFAULT_VALUE_DEPENDENCY,
                    message,
                );
            }
        }
    }

    pub(super) fn check_default_parameter_read(&mut self, expression: ExprId, flow_identity: u32) {
        self.check_versioned_default_parameter_read(expression, flow_identity);
        let Some(name) = self
            .default_parameter_checks
            .uninitialized
            .get(&flow_identity)
            .cloned()
        else {
            return;
        };
        if !self.suppresses_diagnostic(crate::diag::names::UNINITIALIZED_PARAMETER.as_str())
            && self
                .reported_uninitialized_default_parameter_reads
                .insert(expression)
        {
            self.diags.error_named(
                self.span(expression),
                crate::diag::names::UNINITIALIZED_PARAMETER,
                format!("Parameter '{name}' is uninitialized here."),
            );
        }
    }

    pub(super) fn report_uninitialized_default_parameter_write(
        &mut self,
        statement: crate::ast::StmtId,
        flow_identity: u32,
    ) {
        let Some(name) = self
            .default_parameter_checks
            .uninitialized
            .get(&flow_identity)
            .cloned()
        else {
            return;
        };
        if !self.suppresses_diagnostic(crate::diag::names::UNINITIALIZED_PARAMETER.as_str())
            && self
                .reported_uninitialized_default_parameter_writes
                .insert(statement)
        {
            self.diags.error_named(
                self.assignment_target_span(statement),
                crate::diag::names::UNINITIALIZED_PARAMETER,
                format!("Parameter '{name}' is uninitialized here."),
            );
        }
    }
}
