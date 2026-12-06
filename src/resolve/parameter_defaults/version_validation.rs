//! Source-compatibility constraints of a declaration's versioned parameters.

use super::{Checker, CheckerScope, DeclaredParameter, ParameterDefaultFlow, VersionedParameter};
use crate::diag::{names, DiagnosticName, Span};
use crate::fir::{DeclarationFlags, DeclarationId, DeclarationKind};
use crate::kotlin_version::KotlinVersion;
use crate::types::{Ty, TyKind};
use std::cmp::Ordering;

impl Checker<'_> {
    pub(super) fn check_introduced_parameter_owner(
        &mut self,
        declaration: Option<DeclarationId>,
        flow: ParameterDefaultFlow<'_>,
    ) -> bool {
        let diagnostic = match flow {
            ParameterDefaultFlow::LocalFunction(function) => Some((
                function.name_span,
                names::INVALID_VERSIONING_ON_LOCAL_FUNCTION,
                "'@IntroducedAt' annotation cannot be used in local functions.",
            )),
            ParameterDefaultFlow::Constructor { annotation } => annotation.map(|span| {
                (
                span,
                names::INVALID_VERSIONING_ON_ANNOTATION_CLASS,
                "'@IntroducedAt' annotation cannot be used on annotation constructor parameters.",
            )
            }),
            ParameterDefaultFlow::Member(function) => {
                self.introduced_parameter_member_error(declaration, function)
            }
            ParameterDefaultFlow::Function(_) => None,
        };
        let Some((span, name, message)) = diagnostic else {
            return false;
        };
        if !self.suppresses_diagnostic(name.as_str()) {
            self.diags.error_named(span, name, message);
        }
        true
    }

    fn introduced_parameter_member_error(
        &self,
        declaration: Option<DeclarationId>,
        function: &crate::ast::FunDecl,
    ) -> Option<(Span, DiagnosticName, &'static str)> {
        let (index, declaration) = self.resolved_index.zip(declaration)?;
        let member = index.declaration_header(declaration)?;
        let owner = index.declaration_header(member.owner?)?;
        let owner_is_final = owner.flags.has(DeclarationFlags::FINAL);
        let member_is_overridable = !member.flags.has(DeclarationFlags::FINAL)
            && !member.visibility.is_private()
            && (member.flags.has(DeclarationFlags::OPEN)
                || member.flags.has(DeclarationFlags::ABSTRACT)
                || member.flags.has(DeclarationFlags::OVERRIDE)
                || owner.flags.has(DeclarationFlags::INTERFACE));
        let nonfinal_function = names::INVALID_VERSIONING_ON_NONFINAL_FUNCTION;
        // The older checker diagnoses a non-final function before inspecting its owner.
        if member_is_overridable
            && nonfinal_function
                .severity(self.file.language.reference.release())
                .is_some()
        {
            return Some((
                function.name_span,
                nonfinal_function,
                "'@IntroducedAt' annotation cannot be used in non-final methods.",
            ));
        }
        (owner.kind == DeclarationKind::Classifier && !owner_is_final).then_some((
            function.name_span,
            names::INVALID_VERSIONING_ON_NONFINAL_CLASS,
            "'@IntroducedAt' annotation cannot be used in non-final classes.",
        ))
    }

    /// Kotlin 2.5 allows versioned boxed value constructors and inline secondary constructors.
    /// The rule uses the resolved representation and constructor identity.
    pub(super) fn check_introduced_value_class_constructor(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: Option<DeclarationId>,
        flow: ParameterDefaultFlow<'_>,
        parameters: &[DeclaredParameter<'_>],
        versions: &[Option<VersionedParameter>],
    ) -> bool {
        if !matches!(flow, ParameterDefaultFlow::Constructor { .. }) {
            return false;
        }
        let Some((index, constructor)) = self.resolved_index.zip(declaration) else {
            return false;
        };
        let Some(owner) = index
            .declaration_header(constructor)
            .and_then(|header| header.owner)
        else {
            return false;
        };
        let Some(class) = index.declaration_header(owner) else {
            return false;
        };
        let inline = class.flags.has(DeclarationFlags::VALUE);
        let reference = self.file.language.reference;
        let message = if reference.at_least(KotlinVersion::V2_5_0) {
            if !inline
                || self.default_constructor_declaration(Some(owner), None) != Some(constructor)
            {
                return false;
            }
            "'@IntroducedAt' annotation cannot be used in the (single) parameter of an inline value class constructor."
        } else {
            if !inline && !class.flags.has(DeclarationFlags::FULL_VALUE) {
                return false;
            }
            "'@IntroducedAt' annotation cannot be used in the (single) parameter of a value class constructor."
        };
        for (&parameter, version) in parameters.iter().zip(versions) {
            if let Some(version) = version {
                self.report_versioned_parameter(
                    scope,
                    parameter,
                    version.annotation,
                    names::INVALID_VERSIONING_ON_VALUE_CLASS_PARAMETER,
                    message,
                );
            }
        }
        true
    }

    /// Context parameters have no versioned defaults. A local function can independently
    /// disallow the annotation on its declaration, even when only a context parameter uses it.
    pub(super) fn exclude_versioned_context_parameters(
        &mut self,
        scope: &CheckerScope<'_>,
        flow: ParameterDefaultFlow<'_>,
        parameters: &[DeclaredParameter<'_>],
        versions: &mut [Option<VersionedParameter>],
    ) {
        let context_count = match flow {
            ParameterDefaultFlow::Function(function)
            | ParameterDefaultFlow::Member(function)
            | ParameterDefaultFlow::LocalFunction(function) => function.context_count,
            ParameterDefaultFlow::Constructor { .. } => 0,
        };
        for (&parameter, version) in parameters.iter().zip(versions).take(context_count) {
            let Some(version) = version.take() else {
                continue;
            };
            if !self.signature_defaults_only {
                self.report_versioned_parameter(
                    scope,
                    parameter,
                    version.annotation,
                    names::INVALID_VERSIONING_ON_RECEIVER_OR_CONTEXT_PARAMETER_POSITION,
                    "'@IntroducedAt' annotation cannot be used in receiver or context parameter position.",
                );
            }
        }
    }

    pub(super) fn check_introduced_parameter_layout(
        &mut self,
        scope: &CheckerScope<'_>,
        declaration: Option<DeclarationId>,
        parameters: &[DeclaredParameter<'_>],
        types: &[Ty],
        versions: &[Option<VersionedParameter>],
    ) {
        let defaults = self
            .resolved_index
            .zip(declaration)
            .and_then(|(index, declaration)| {
                let callable = index.callable_for_declaration(declaration)?;
                index.callable_default_bitmap(callable.id)
            });
        let mut previous: Option<(usize, &VersionedParameter)> = None;
        for (ordinal, (&parameter, version)) in parameters.iter().zip(versions).enumerate() {
            let optional = parameter.default.is_some()
                || defaults.as_ref().and_then(|defaults| defaults.get(ordinal)) == Some(&true);
            let Some(version) = version else {
                let trailing_lambda = ordinal + 1 == parameters.len()
                    && matches!(types[ordinal].non_null().kind(), TyKind::Fun(_));
                if previous.is_some() && !optional && !trailing_lambda {
                    self.report_versioned_parameter(
                        scope,
                        parameter,
                        parameter.declaration,
                        names::INVALID_NON_OPTIONAL_PARAMETER_POSITION,
                        "A required parameter appears after an optional parameter annotated with '@IntroducedAt', which may cause source-level incompatibility.",
                    );
                }
                continue;
            };
            if parameter.is_vararg {
                self.report_versioned_parameter(
                    scope,
                    parameter,
                    version.annotation,
                    names::INVALID_VERSIONING_ON_VARARG,
                    "'@IntroducedAt' annotation cannot be used in a function with 'vararg'.",
                );
            } else {
                self.with_parameter_policies(scope, parameter, |checker| {
                    checker.check_introduced_parameter_requiredness(version.annotation, optional);
                });
            }
            if let Some((prior, latest)) = previous.filter(|(_, latest)| {
                latest.version.cmp_as_kotlinc(&version.version) == Ordering::Greater
            }) {
                let name = parameters[prior].name;
                let ty = self.diagnostic_type_name(types[prior], &[types[prior]]);
                let default = if parameters[prior].default.is_some() {
                    " = ..."
                } else {
                    ""
                };
                self.report_versioned_parameter(
                    scope,
                    parameter,
                    version.annotation,
                    names::NON_ASCENDING_VERSION_ANNOTATION,
                    format!(
                        "Version '{}' is lower than a previous one ('{}' from '{name}: {ty}{default}'). This may cause source-level incompatibilities.",
                        version.spelling, latest.spelling,
                    ),
                );
            } else {
                previous = Some((ordinal, version));
            }
        }
    }

    pub(in crate::resolve) fn check_introduced_parameter_requiredness(
        &mut self,
        annotation: Span,
        optional: bool,
    ) {
        let diagnostic = names::INVALID_VERSIONING_ON_NON_OPTIONAL;
        if !optional && !self.suppresses_diagnostic(diagnostic.as_str()) {
            self.diags.error_named(
                annotation,
                diagnostic,
                "'@IntroducedAt' annotation can only be added to parameters with default values.",
            );
        }
    }

    fn report_versioned_parameter(
        &mut self,
        scope: &CheckerScope<'_>,
        parameter: DeclaredParameter<'_>,
        span: Span,
        diagnostic: DiagnosticName,
        message: impl Into<String>,
    ) {
        self.with_parameter_policies(scope, parameter, |checker| {
            if !checker.suppresses_diagnostic(diagnostic.as_str()) {
                checker.diags.error_named(span, diagnostic, message);
            }
        });
    }
}
