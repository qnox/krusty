//! Lower the prepared dependency templates the serialized source can call.

use crate::backend::{
    CheckedBackendCallables, CheckedDependencyInlineBodies, CheckedDependencyInlineBody,
};
use crate::fir::ExternalCallableId;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee, ExprId, FunId, IrExpr, IrFile};
use crate::klib_lowering::{lower_serialized_inline_template, TemplateCallees};
use crate::libraries::{
    DependencyBodyFacts, ExternalCallableRealization, KlibDependencyCallable, SemanticPlatform,
};
use crate::plugins::PluginHost;
use crate::types::Ty;

pub(super) fn for_roots(
    file: &IrFile,
    roots: &[ExprId],
    platform: &dyn SemanticPlatform,
    plugins: &PluginHost,
) -> Option<CheckedDependencyInlineBodies> {
    let facts = platform.klib_dependency_body_facts()?;
    let mut ir = IrFile::default();
    let mut templates = HashMap::default();
    let mut visited = HashSet::default();
    let mut candidates = Vec::new();
    let mut generated_calls = HashMap::default();
    queue_dependencies(
        file,
        roots,
        platform,
        facts,
        &mut candidates,
        &mut generated_calls,
    );
    while let Some(identity) = candidates.pop() {
        if !visited.insert(identity) {
            continue;
        }
        let Some(selected) = platform.external_callable(identity) else {
            continue;
        };
        let Some(body_callable) = selected.klib_body_callable() else {
            continue;
        };
        let Some((prepared, source)) = facts.first_stage_inline_source(body_callable.identity())
        else {
            continue;
        };
        let Some(function) = lower(
            &mut ir,
            &selected,
            body_callable.identity(),
            platform,
            plugins,
            facts,
            prepared,
        ) else {
            continue;
        };
        templates.insert(
            identity,
            CheckedDependencyInlineBody {
                function,
                source_name: source.name,
                line_start_offsets: source.line_start_offsets,
                first_relevant_line_index: source.first_relevant_line_index,
            },
        );
        if let Some(root) = ir
            .functions
            .get(function as usize)
            .and_then(|function| function.body)
        {
            queue_dependencies(
                &ir,
                &[root],
                platform,
                facts,
                &mut candidates,
                &mut generated_calls,
            );
        }
    }
    if templates.is_empty() {
        return None;
    }
    let callables = CheckedBackendCallables::freeze(&ir, platform).ok()?;
    Some(CheckedDependencyInlineBodies {
        ir,
        callables,
        templates,
        generated_calls,
    })
}

fn queue_dependencies(
    ir: &IrFile,
    roots: &[ExprId],
    platform: &dyn SemanticPlatform,
    facts: DependencyBodyFacts<'_>,
    candidates: &mut Vec<ExternalCallableId>,
    generated_calls: &mut HashMap<Ty, ExternalCallableId>,
) {
    for expression in serialized_expressions(ir, roots) {
        match ir.expr(expression) {
            IrExpr::Call {
                callee,
                dispatch_receiver,
                ..
            } => match callee.as_ref() {
                Callee::External {
                    target,
                    default_provider: None,
                    substitutions,
                    defaults,
                    ..
                } if substitutions.is_empty() && defaults.is_empty() => {
                    // A source extension puts its receiver in the separate operand slot.
                    // An instance member uses the same slot for dispatch.
                    if dispatch_receiver.is_none()
                        || platform.external_callable(*target).is_some_and(|selected| {
                            selected.kind == crate::libraries::ExternalCallableKind::Extension
                        })
                    {
                        candidates.push(*target);
                    }
                }
                Callee::Intrinsic {
                    operation:
                        crate::ir::IrIntrinsic::NullableAnyToString {
                            inline_dependency: Some(identity),
                        },
                    ..
                } => candidates.push(*identity),
                _ => {}
            },
            IrExpr::StringConcat(_, crate::ir::IrConcatForm::Source(steps)) => {
                candidates.extend(steps.iter().filter_map(|step| match step {
                    crate::ir::IrConcatStep::Plus {
                        inline_dependency, ..
                    }
                    | crate::ir::IrConcatStep::NullableToString { inline_dependency } => {
                        *inline_dependency
                    }
                    _ => None,
                }));
            }
            IrExpr::Vararg { array_type, .. } if !generated_calls.contains_key(array_type) => {
                let Some(signature) =
                    crate::libraries::primitive_klib_array_factory_signature(*array_type)
                else {
                    continue;
                };
                let Some(declaration) = facts.bodies().platform_function(&signature, platform)
                else {
                    continue;
                };
                let Some((identity, _)) = platform.external_callable_by_dependency(&declaration)
                else {
                    continue;
                };
                generated_calls.insert(*array_type, identity);
                candidates.push(identity);
            }
            _ => {}
        }
    }
}

/// The writer emits a lambda's implementation body, not its separate cloning-only template.
fn serialized_expressions(ir: &IrFile, roots: &[ExprId]) -> Vec<ExprId> {
    let mut visited = HashSet::default();
    let mut pending = roots.to_vec();
    let mut expressions = Vec::new();
    while let Some(expression) = pending.pop() {
        if !visited.insert(expression) {
            continue;
        }
        expressions.push(expression);
        match ir.expr(expression) {
            IrExpr::Lambda {
                impl_fn,
                captures,
                sam,
                ..
            } => {
                pending.extend(captures);
                if sam.is_none() {
                    pending.extend(
                        ir.functions
                            .get(*impl_fn as usize)
                            .and_then(|function| function.body),
                    );
                }
            }
            IrExpr::CallableReference(reference) => {
                crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
                pending.extend(
                    ir.functions
                        .get(reference.adapter as usize)
                        .and_then(|function| function.body),
                );
            }
            _ => crate::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child)),
        }
    }
    expressions
}

fn lower(
    ir: &mut IrFile,
    selected: &ExternalCallableRealization,
    identity: &KlibDependencyCallable,
    platform: &dyn SemanticPlatform,
    plugins: &PluginHost,
    facts: crate::libraries::DependencyBodyFacts<'_>,
    prepared: &crate::klib_libraries::KlibDeclarationBodies,
) -> Option<FunId> {
    let checked = crate::compiler::checked_klib_bodies::for_checked_klib_bodies(
        platform,
        facts.bodies(),
        [selected.klib_body_callable()?],
        &[],
    )
    .ok()?;
    checked.type_hierarchy()?;
    let callees = TemplateCallees {
        declarations: facts.bodies(),
        references: facts.references(),
        source: platform,
        dependency_facts: &checked,
        compiler_implemented: &|callee| {
            super::dependency_inline_templates::compiler_implemented(platform, plugins, callee)
        },
        reified_marker: &|callable| plugins.reified_marker_of(callable),
    };
    lower_serialized_inline_template(ir, selected, prepared, callees)?
        .map(|template| template.function)
        .map_err(|error| {
            crate::trace_compiler!(
                "lower",
                "first-stage inline template `{identity:?}` declined: {error}"
            );
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::IrFunction;

    #[test]
    fn walks_the_serialized_lambda_body_and_skips_cloning_only_and_orphan_nodes() {
        let mut ir = IrFile::default();
        let captured = ir.add_expr(IrExpr::UnitInstance);
        let implementation = ir.add_expr(IrExpr::UnitInstance);
        let inline_template = ir.add_expr(IrExpr::UnitInstance);
        ir.add_expr(IrExpr::UnitInstance);
        ir.functions.push(IrFunction {
            name: "lambda".to_owned(),
            params: vec![Ty::Unit],
            ret: Ty::Unit,
            body: Some(implementation),
            is_static: true,
            dispatch_receiver: None,
            param_checks: Vec::new(),
        });
        let lambda = ir.add_expr(IrExpr::Lambda {
            impl_fn: 0,
            arity: 0,
            captures: vec![captured],
            sam: None,
            inline_body: Some(inline_template),
        });

        let reached = serialized_expressions(&ir, &[lambda]);
        assert_eq!(reached, [lambda, implementation, captured]);
    }
}
