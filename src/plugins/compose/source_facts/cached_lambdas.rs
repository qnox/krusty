//! Lambdas a composable body passes to parameters that are not composable, which kotlinc's
//! `ComposerLambdaMemoization` keeps in the composition: `remember(captures) { lambda }`.

use super::super::class_stability::ParameterStability;
use super::inline_library_calls::LambdaPlacement;
use super::*;

/// A lambda a composable call passes to a parameter that is not composable.
pub(in crate::plugins::compose) struct CachedLambda {
    pub(in crate::plugins::compose) call: ExprId,
    pub(in crate::plugins::compose) lambda: ExprId,
    pub(in crate::plugins::compose) implementation: FunId,
    /// The tracked parameters of its function it captures, in the order it captures them, which
    /// are the keys its cache compares.
    pub(in crate::plugins::compose) captures: Vec<u32>,
    /// The lambda's UTF-16 start and end offsets from the start of its function, which the key of
    /// its source-information marker hashes with the function's own.
    pub(in crate::plugins::compose) offsets: (i32, i32),
    /// The marker's source information: `CC(remember):<file>#<package hash of the runtime>`.
    pub(in crate::plugins::compose) information: String,
    /// The lambda's span, which the function's source information lists before its call.
    pub(super) span: crate::diag::Span,
}

/// The package of the runtime's `remember`, which names the file in its markers' information.
const REMEMBER_PACKAGE: &str = "androidx.compose.runtime";

impl BodyScope<'_> {
    /// The lambdas the `direct` calls of a function pass to parameters that are not composable
    /// and that the callee receives as a function value, or the lambda and why it is not covered.
    /// `stabilities` is the stability of each value of the function's frame, which the keys of a
    /// lambda's cache are read from.
    pub(super) fn cached_lambdas(
        &self,
        ir: &IrFile,
        direct: &[ExprId],
        passed: &[LambdaArgument],
        function_start: crate::diag::Span,
        stabilities: &[Result<ParameterStability, &'static str>],
    ) -> Result<Vec<CachedLambda>, (ExprId, &'static str)> {
        let mut cached = Vec::new();
        for &call in direct {
            if !self.calls.contains_key(&call) {
                continue;
            }
            let IrExpr::Call {
                callee,
                args,
                dispatch_receiver,
                ..
            } = &ir.exprs[call as usize]
            else {
                continue;
            };
            for (parameter, argument) in supplied_arguments(callee, args) {
                let IrExpr::Lambda {
                    impl_fn,
                    captures,
                    sam: None,
                    ..
                } = &ir.exprs[argument as usize]
                else {
                    continue;
                };
                if passed.iter().any(|passed| passed.lambda == argument)
                    || self.lambda_placement(ir, call, argument) != Some(LambdaPlacement::Value)
                {
                    continue;
                }
                // An argument before it is on the operand stack while the group creates the
                // lambda, and kotlinc's inliner then moves that stack into locals around the
                // lambda's body, which the JVM backend does not place yet.
                if parameter > 0 || dispatch_receiver.is_some() {
                    return Err((
                        argument,
                        "a lambda the composition keeps, passed after another argument of its \
                         call",
                    ));
                }
                let mut keys = Vec::with_capacity(captures.len());
                for &capture in captures {
                    let IrExpr::GetValue(index) = ir.exprs[capture as usize] else {
                        return Err((
                            argument,
                            "a lambda that captures anything but a parameter, passed from a \
                             composable body",
                        ));
                    };
                    let Some(stability) = stabilities.get(index as usize) else {
                        return Err((
                            argument,
                            "a lambda that captures a local variable, passed from a composable \
                             body",
                        ));
                    };
                    if !matches!(stability, Ok(ParameterStability::Stable)) {
                        return Err((
                            argument,
                            "a lambda that captures a parameter whose type is not known to be \
                             stable, passed from a composable body",
                        ));
                    }
                    keys.push(index);
                }
                let Some(span) = self.source.expression_span(ir, argument) else {
                    return Err((argument, "a lambda without a source position"));
                };
                let offset = |at| {
                    self.positions.unit(at) as i32 - self.positions.unit(function_start.lo) as i32
                };
                cached.push(CachedLambda {
                    call,
                    lambda: argument,
                    implementation: *impl_fn,
                    captures: keys,
                    offsets: (offset(span.lo), offset(span.hi)),
                    information: format!(
                        "CC(remember):{}",
                        file_reference(self.source.file_name, REMEMBER_PACKAGE)
                    ),
                    span,
                });
            }
        }
        Ok(cached)
    }
}
