use super::{Expr, ExprId, File};

impl File {
    /// Function literals and callable references await a selected callable shape. Class literals
    /// are ordinary values; the parser records their syntax separately from backticked `class`.
    pub(crate) fn is_callable_syntax(&self, expression: ExprId) -> bool {
        self.yields_lambda_literal(expression)
            || (matches!(self.expr(expression), Expr::CallableRef { .. })
                && !self.class_literal_references.contains(&expression.0))
    }

    /// Whether `expression` is a lambda literal or can produce one as the value of a conditional.
    /// Its parameter has to shape it, so it contributes no input evidence before selection.
    pub(crate) fn yields_lambda_literal(&self, expression: ExprId) -> bool {
        let mut values = Vec::new();
        terminal_value_expressions(self, expression, &|_| true, &mut values);
        values
            .into_iter()
            .any(|value| matches!(self.expr(value), Expr::Lambda { .. }))
    }
}

/// The expressions whose values `expression` can produce: a block's trailing value, each branch of
/// an `if` with an `else` or an exhaustive `when`, both sides of an elvis, and a `try`'s body and
/// catches, recursively. Any other expression is its own value.
pub(crate) fn terminal_value_expressions(
    file: &File,
    expression: ExprId,
    is_exhaustive: &impl Fn(ExprId) -> bool,
    out: &mut Vec<ExprId>,
) {
    match file.expr(expression) {
        Expr::Block {
            trailing: Some(trailing),
            ..
        } => terminal_value_expressions(file, *trailing, is_exhaustive, out),
        Expr::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => {
            terminal_value_expressions(file, *then_branch, is_exhaustive, out);
            terminal_value_expressions(file, *else_branch, is_exhaustive, out);
        }
        Expr::When { arms, .. }
            if is_exhaustive(expression) || arms.iter().any(|arm| arm.conditions.is_empty()) =>
        {
            for arm in arms {
                terminal_value_expressions(file, arm.body, is_exhaustive, out);
            }
        }
        Expr::Elvis { lhs, rhs } => {
            terminal_value_expressions(file, *lhs, is_exhaustive, out);
            terminal_value_expressions(file, *rhs, is_exhaustive, out);
        }
        Expr::Try { body, catches, .. } => {
            terminal_value_expressions(file, *body, is_exhaustive, out);
            for catch in catches {
                terminal_value_expressions(file, catch.body, is_exhaustive, out);
            }
        }
        _ => out.push(expression),
    }
}

/// The expressions whose values `expression` can produce: a block's trailing value, each branch of
/// an `if` with an `else` or an exhaustive `when`, both sides of an elvis, and a `try`'s body and
/// catches, recursively. Any other expression is its own value.
pub(crate) fn terminal_value_expressions(
    file: &File,
    expression: ExprId,
    is_exhaustive: &impl Fn(ExprId) -> bool,
    out: &mut Vec<ExprId>,
) {
    match file.expr(expression) {
        Expr::Block {
            trailing: Some(trailing),
            ..
        } => terminal_value_expressions(file, *trailing, is_exhaustive, out),
        Expr::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => {
            terminal_value_expressions(file, *then_branch, is_exhaustive, out);
            terminal_value_expressions(file, *else_branch, is_exhaustive, out);
        }
        Expr::When { arms, .. }
            if is_exhaustive(expression) || arms.iter().any(|arm| arm.conditions.is_empty()) =>
        {
            for arm in arms {
                terminal_value_expressions(file, arm.body, is_exhaustive, out);
            }
        }
        Expr::Elvis { lhs, rhs } => {
            terminal_value_expressions(file, *lhs, is_exhaustive, out);
            terminal_value_expressions(file, *rhs, is_exhaustive, out);
        }
        Expr::Try { body, catches, .. } => {
            terminal_value_expressions(file, *body, is_exhaustive, out);
            for catch in catches {
                terminal_value_expressions(file, catch.body, is_exhaustive, out);
            }
        }
        _ => out.push(expression),
    }
}

pub fn first_lambda_param_or_it(params: &[String]) -> String {
    params.first().cloned().unwrap_or_else(|| "it".to_string())
}

pub fn lambda_params_or_implicit(
    params: &[String],
    arity: usize,
    has_explicit_arrow: bool,
) -> Option<Vec<String>> {
    if !params.is_empty() {
        Some(params.to_vec())
    } else if arity == 1 && !has_explicit_arrow {
        Some(vec![first_lambda_param_or_it(params)])
    } else if arity == 0 {
        Some(Vec::new())
    } else {
        None
    }
}

/// The source receiver written on an ordinary or safe call. This is syntax ownership only;
/// resolution still selects the declaration and receiver type.
pub(crate) fn explicit_call_receiver(file: &File, expression: ExprId) -> Option<ExprId> {
    match file.expr(expression) {
        Expr::Call { callee, .. } => match file.expr(*callee) {
            Expr::Member { receiver, .. } => Some(*receiver),
            _ => None,
        },
        Expr::SafeCall { receiver, .. } => Some(*receiver),
        _ => None,
    }
}
