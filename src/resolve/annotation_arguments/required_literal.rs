//! Arguments queried by the compiler before ordinary annotation constants are folded.

use super::*;
use crate::features::DeprecationMigration;

impl Checker<'_> {
    pub(super) fn report_required_annotation_literal(
        &mut self,
        annotation: TypeName,
        parameter: &str,
        argument: ExprId,
    ) {
        let policy = self
            .file
            .language
            .deprecation_migrations
            .policy(DeprecationMigration::CompilerRequiredAnnotationString);
        if !policy.completed
            && (policy.warning_format.is_none() || self.fragment.publishes_annotation_metadata())
        {
            return;
        }
        let requires_literal = (annotation.matches("kotlin/jvm/JvmName") && parameter == "name")
            || (annotation.matches("kotlin/SinceKotlin") && parameter == "version")
            || (annotation.matches("kotlin/DeprecatedSinceKotlin")
                && matches!(parameter, "warningSince" | "errorSince" | "hiddenSince"));
        if !requires_literal
            || self.expr_types[argument.0 as usize] == Ty::Error
            || matches!(
                self.file.expr(argument),
                Expr::StringLit(_)
                    | Expr::IntLit(_)
                    | Expr::LongLit(_)
                    | Expr::UIntLit(_)
                    | Expr::ULongLit(_)
                    | Expr::FloatLit(_)
                    | Expr::DoubleLit(_)
                    | Expr::BoolLit(_)
                    | Expr::CharLit(_)
                    | Expr::NullLit
            )
        {
            return;
        }
        let message = format!(
            "The argument passed for parameter '{parameter}' must be a literal: it can be \
             requested before constant expressions are evaluated."
        );
        let warning = policy
            .warning_format
            .as_ref()
            .map(|format| format.message(&message));
        self.report_deprecation_error(
            self.span(argument),
            policy.completed,
            warning.as_deref(),
            DeprecationNames {
                error: crate::diag::names::COMPILER_REQUIRED_ANNOTATION_ARGUMENT_MUST_BE_LITERAL_ERROR,
                warning: crate::diag::names::COMPILER_REQUIRED_ANNOTATION_ARGUMENT_MUST_BE_LITERAL_WARNING,
            },
            &message,
        );
    }
}
