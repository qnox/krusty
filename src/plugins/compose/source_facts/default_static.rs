//! kotlinc's `isStatic` for the default argument of a composable parameter, which decides whether
//! the group assigns it before the body (static) or evaluates it in a defaults group of its own.
//!
//! Only the shapes whose answer is certain are decided. Anything else is `None`, which the caller
//! declines rather than guesses.

use super::super::class_stability::ParameterStability;
use crate::ir::{Callee, ExprId, IrExpr, IrFile};
use crate::plugins::runtime_declarations::PluginRuntime;
use crate::plugins::PluginSourceView;

/// What the file's checked facts say of the calls a default may contain.
pub(super) struct StaticFacts<'a> {
    pub(super) source: &'a PluginSourceView<'a>,
    /// The runtime, which decides the stability of the type arguments a known stable function's
    /// mask selects.
    pub(super) runtime: &'a dyn PluginRuntime,
    /// The calls whose selected declaration is composable, which a default group would have to
    /// give a composer.
    pub(super) composable_calls: &'a dyn Fn(ExprId) -> bool,
}

/// kotlinc's `IrExpression.isStatic` of the default `expression`, or `None` when the pass does
/// not decide this shape yet.
pub(super) fn is_static(ir: &IrFile, facts: &StaticFacts<'_>, expression: ExprId) -> Option<bool> {
    match &ir.exprs[expression as usize] {
        IrExpr::Const(_) | IrExpr::SingletonValue { .. } | IrExpr::EnumEntry { .. } => Some(true),
        IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } => {
            if (facts.composable_calls)(expression) {
                return None;
            }
            // A function that is not `@Stable` is never static, whatever its arguments are; a
            // `@Stable` one depends on the stability of its result, which is not decided here.
            let mask = match &**callee {
                Callee::External { target, .. } => {
                    if facts
                        .source
                        .checked
                        .dependency_annotations(*target)
                        .iter()
                        .any(|annotation| *annotation == crate::types::type_name(STABLE))
                    {
                        return None;
                    }
                    facts
                        .source
                        .checked
                        .dependency_callable(*target)
                        .and_then(known_stable_function_mask)
                }
                other => {
                    let function = other.source_function()?;
                    if ir
                        .function_source_annotations
                        .get(&function)
                        .into_iter()
                        .flatten()
                        .any(|annotation| *annotation == crate::types::type_name(STABLE))
                        || ir
                            .function_annotations
                            .get(&function)
                            .is_some_and(|annotations| {
                                annotations.applications().any(|applied| {
                                    applied.internal == crate::types::type_name(STABLE)
                                })
                            })
                    {
                        return None;
                    }
                    None
                }
            };
            let Some(mask) = mask else {
                return Some(false);
            };
            // A known stable function is static when the type arguments its mask selects are
            // stable and every operand is.
            if !masked_arguments_are_stable(ir, facts, expression, mask)? {
                return Some(false);
            }
            all_static(ir, facts, dispatch_receiver.iter().chain(args).copied())
        }
        // A `vararg` is not an array here: its elements are what has to be static.
        IrExpr::Vararg {
            elements, spreads, ..
        } => {
            if spreads.iter().any(|&spread| spread) {
                return None;
            }
            all_static(ir, facts, elements.iter().copied())
        }
        _ => None,
    }
}

/// Whether every operand is static: `Some(false)` as soon as one certainly is not.
fn all_static(
    ir: &IrFile,
    facts: &StaticFacts<'_>,
    operands: impl Iterator<Item = ExprId>,
) -> Option<bool> {
    let mut all = Some(true);
    for operand in operands {
        match is_static(ir, facts, operand) {
            Some(true) => {}
            Some(false) => return Some(false),
            None => all = None,
        }
    }
    all
}

const STABLE: &str = "androidx/compose/runtime/Stable";

/// Whether `declaration` is one of the functions the plugin knows to return a stable value
/// whatever it is called with (`KnownStableConstructs.stableFunctions`).
fn known_stable_function_mask(
    declaration: crate::plugins::DependencyDeclaration<'_>,
) -> Option<u32> {
    super::super::class_stability::known_stable_function_mask(declaration.owner, declaration.name)
}

/// Whether the type arguments of the call `call` that `mask` selects are stable, which kotlinc's
/// `isStatic` asks of a known stable function (`listOf(Unstable())` is not static). The type
/// arguments are read from the call's result type, whose arguments are the function's in order.
/// `None` when the stability of a selected argument is decided when the code runs.
fn masked_arguments_are_stable(
    ir: &IrFile,
    facts: &StaticFacts<'_>,
    call: ExprId,
    mask: u32,
) -> Option<bool> {
    let result = ir.logical_type(call)?;
    let mut stable = true;
    for (index, &argument) in result.type_args().iter().enumerate() {
        if mask & (1 << index) == 0 {
            continue;
        }
        match super::super::class_stability::parameter_stability(ir, facts.runtime, argument)
            .ok()?
        {
            ParameterStability::Stable => {}
            ParameterStability::Unstable => stable = false,
            ParameterStability::Undecided => return None,
        }
    }
    Some(stable)
}
