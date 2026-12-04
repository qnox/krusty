//! Lower the prepared dependency templates the serialized source can call.

use crate::backend::{
    CheckedBackendCallables, CheckedDependencyInlineBodies, CheckedDependencyInlineBody,
};
use crate::fir::ExternalCallableId;
use crate::fx_hash::{HashMap, HashSet};
use crate::ir::{Callee, FunId, IrExpr, IrFile};
use crate::klib_lowering::{lower_inline_template, TemplateCallees};
use crate::libraries::{ExternalCallableRealization, KlibDependencyCallable, SemanticPlatform};

pub(super) fn for_source(
    file: &IrFile,
    platform: &dyn SemanticPlatform,
) -> Option<CheckedDependencyInlineBodies> {
    let facts = platform.klib_dependency_body_facts()?;
    let mut ir = IrFile::default();
    let mut templates = HashMap::default();
    let mut visited = HashSet::default();
    let mut candidates = called_dependencies(&file.exprs).collect::<Vec<_>>();
    let mut generated_calls = HashMap::default();
    for (array, signature) in file
        .exprs
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Vararg { array_type, .. } => {
                crate::libraries::primitive_klib_array_factory_signature(*array_type)
                    .map(|signature| (*array_type, signature))
            }
            _ => None,
        })
        .collect::<HashSet<_>>()
    {
        let Some(declaration) = facts.bodies().platform_function(&signature, platform) else {
            continue;
        };
        let Some((identity, _)) = platform.external_callable_by_dependency(&declaration) else {
            continue;
        };
        generated_calls.insert(array, identity);
        candidates.push(identity);
    }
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
        let previous = ir.exprs.len();
        let Some(function) = lower(
            &mut ir,
            &selected,
            body_callable.identity(),
            platform,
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
        candidates.extend(called_dependencies(&ir.exprs[previous..]));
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

fn called_dependencies(expressions: &[IrExpr]) -> impl Iterator<Item = ExternalCallableId> + '_ {
    expressions
        .iter()
        .filter_map(|expression| match expression {
            IrExpr::Call {
                callee,
                dispatch_receiver: None,
                ..
            } => match callee.as_ref() {
                Callee::External {
                    target,
                    default_provider: None,
                    extension_receiver_parameter: None,
                    substitutions,
                    defaults,
                    ..
                } if substitutions.is_empty() && defaults.is_empty() => Some(*target),
                _ => None,
            },
            _ => None,
        })
}

fn lower(
    ir: &mut IrFile,
    selected: &ExternalCallableRealization,
    identity: &KlibDependencyCallable,
    platform: &dyn SemanticPlatform,
    facts: crate::libraries::DependencyBodyFacts<'_>,
    prepared: &crate::klib_libraries::KlibDeclarationBodies,
) -> Option<FunId> {
    let checked = crate::resolve::for_checked_klib_bodies(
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
    };
    lower_inline_template(ir, selected, prepared, callees)?
        .map(|template| template.function)
        .map_err(|error| {
            crate::trace_compiler!(
                "lower",
                "first-stage inline template `{identity:?}` declined: {error}"
            );
        })
        .ok()
}
