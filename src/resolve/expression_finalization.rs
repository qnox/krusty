//! Validate a finalized expression and record its checked value facts before lexical cleanup.

use super::{Checker, CheckerScope, ExprId, Ty};

mod missing_dependency_classes;

pub(super) fn finalize(
    checker: &mut Checker<'_>,
    scope: &CheckerScope<'_>,
    expression: ExprId,
    ty: Ty,
) {
    checker.check_expression_usage(scope, expression);
    checker.check_expression_rules(expression);
    checker.check_suspend_call_form(expression);
    checker.check_lambda_rules(scope, expression, ty);
    checker.check_static_access_type_arguments(expression);
    checker.check_expression_qualifier_tree(expression);
    checker.finish_return_value_check(expression, ty);
    checker.check_reified_type_arguments(scope, expression);
    checker.check_array_of_nothing_expression(expression, ty);
    checker.check_expression_missing_supertypes(expression);
    checker.check_expression_missing_classes(expression, ty);
    checker.record_flexible_value(expression);
    checker.record_checked_read_intersection(scope, expression);
    checker.record_declined_property_read(scope, expression);
}
