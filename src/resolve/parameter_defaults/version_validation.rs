//! Source-compatibility constraints of a declaration's versioned parameters.

use super::{Checker, CheckerScope, DeclaredParameter, VersionedParameter};
use crate::diag::{names, DiagnosticName, Span};
use crate::fir::DeclarationId;
use crate::types::{Ty, TyKind};
use std::cmp::Ordering;

impl Checker<'_> {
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
            } else if !optional {
                self.report_versioned_parameter(
                    scope,
                    parameter,
                    version.annotation,
                    names::INVALID_VERSIONING_ON_NON_OPTIONAL,
                    "'@IntroducedAt' annotation can only be added to parameters with default values.",
                );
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
