use crate::fir::{DeclarationId, DeclarationKind, FirBody, ResolvedModuleIndex};
use crate::ir::{IrCheckedClassInitializer, IrCheckedEnumEntryBody, IrExpr, IrFile, IrNodeOrigin};

use super::{lower_body_with_context, FileLoweringContext, FirFileLoweringFailure};

pub(super) fn accept_non_callable_body(
    declaration: DeclarationId,
    body: FirBody,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    local_callables: &mut FileLoweringContext,
) -> Result<(), FirFileLoweringFailure> {
    let anchor = index.declaration_anchor(declaration).ok_or(
        FirFileLoweringFailure::UnsupportedCallableOwner(declaration),
    )?;
    let origin = body
        .roots()
        .first()
        .and_then(|root| body.statement(*root))
        .map(|statement| statement.origin);
    let lowered = lower_body_with_context(body, index, ir, local_callables)
        .map_err(FirFileLoweringFailure::Body)?;
    if !lowered.defaults.is_empty() || lowered.result_type.is_some() || lowered.implicit_return {
        return Err(FirFileLoweringFailure::ResultTypeMismatch(declaration));
    }
    match anchor.kind {
        DeclarationKind::Initializer => {
            if ir
                .checked_class_initializers
                .iter()
                .any(|initializer| initializer.declaration == declaration)
            {
                return Err(FirFileLoweringFailure::DuplicateNonCallableBody(
                    declaration,
                ));
            }
            let class_declaration =
                anchor
                    .owner
                    .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                        declaration,
                    ))?;
            let class = class_for(class_declaration, ir)?;
            let initializer_block =
                lowered
                    .root_block
                    .ok_or(FirFileLoweringFailure::MissingInitializerRootBlock(
                        declaration,
                    ))?;
            let roots = lowered.roots.into_vec();
            // A script's statements are its class's initializers, but no `init { … }` encloses
            // them, so they have no boundary lines of their own.
            if !ir.classes[class as usize].is_script {
                ir.initializer_blocks.insert(initializer_block);
            }
            let body = effect_block(roots, origin, ir);
            ir.checked_class_initializers
                .push(IrCheckedClassInitializer {
                    declaration,
                    initialization_order: index
                        .declaration_header(declaration)
                        .and_then(|header| header.initialization_order)
                        .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                            declaration,
                        ))?,
                    source_order: index
                        .source_order(declaration)
                        .ok_or(FirFileLoweringFailure::MissingSourceOrder(declaration))?,
                    class,
                    body,
                });
        }
        DeclarationKind::EnumEntry => {
            let class_declaration =
                anchor
                    .owner
                    .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                        declaration,
                    ))?;
            let class = class_for(class_declaration, ir)?;
            let name = index
                .declaration_name(declaration)
                .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                    declaration,
                ))?
                .to_owned();
            let ordinal = enum_entry_ordinal(index, class_declaration, declaration).ok_or(
                FirFileLoweringFailure::UnsupportedCallableOwner(declaration),
            )?;
            let construction = exactly_one_root(lowered.roots.into_vec(), declaration)?;
            if ir
                .checked_enum_entry_bodies
                .insert(
                    declaration,
                    IrCheckedEnumEntryBody {
                        declaration,
                        class,
                        ordinal,
                        name,
                        construction,
                    },
                )
                .is_some()
            {
                return Err(FirFileLoweringFailure::DuplicateNonCallableBody(
                    declaration,
                ));
            }
        }
        DeclarationKind::Function
        | DeclarationKind::Classifier
        | DeclarationKind::Property
        | DeclarationKind::TypeAlias
        | DeclarationKind::Constructor
        | DeclarationKind::Accessor => {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ));
        }
    }
    Ok(())
}

pub(super) fn finalize_enum_entries(ir: &mut IrFile) -> Result<(), FirFileLoweringFailure> {
    let entries = ir
        .checked_enum_entry_bodies
        .values()
        .cloned()
        .collect::<Vec<_>>();
    for entry in entries {
        let (argument_prelude, construction) = match ir.expr(entry.construction) {
            IrExpr::New { .. } => (Vec::new(), entry.construction),
            IrExpr::Block {
                stmts,
                value: Some(construction),
            } if matches!(ir.expr(*construction), IrExpr::New { .. }) => {
                (stmts.clone(), *construction)
            }
            _ => {
                return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                    entry.declaration,
                ));
            }
        };
        let (classifier, arguments, constructor_parameters, default_parameters) =
            match ir.expr(construction) {
                IrExpr::New {
                    internal,
                    args,
                    ctor_params,
                    defaults,
                    default_prefix_count,
                    ..
                } => (
                    *internal,
                    args.clone(),
                    ctor_params.clone(),
                    defaults
                        .iter()
                        .map(|parameter| *parameter + *default_prefix_count)
                        .collect::<Vec<_>>(),
                ),
                _ => unreachable!("construction shape was checked above"),
            };
        let constructor = ir
            .construction_targets
            .remove(&construction)
            .ok_or(FirFileLoweringFailure::MissingCallable(entry.declaration))?;
        let expected_classifier = ir
            .classes
            .get(entry.class as usize)
            .map(|class| class.fq_name_id())
            .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                entry.declaration,
            ))?;
        if classifier != expected_classifier {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                entry.declaration,
            ));
        }
        let (subclass, entry_line) = ir.classes[entry.class as usize]
            .enum_entries
            .get(entry.ordinal as usize)
            .map_or((None, 0), |entry| (entry.subclass, entry.decl_line));
        let constructor_parameters = constructor_parameters.unwrap_or_else(|| {
            ir.classes[entry.class as usize]
                .ctor_args
                .iter()
                .map(|parameter| parameter.ty)
                .collect()
        });
        if let Some(subclass) = subclass {
            // A constant with a body is an instance of its own subclass, and that subclass's
            // constructor is what calls the enum's: the arguments are its superclass call, evaluated
            // inside it, as for any `class B : A(args)`. The constant itself is constructed bare.
            let subclass = ir
                .class_id_by_name(subclass)
                .ok_or(FirFileLoweringFailure::MissingClassifier(entry.declaration))?;
            let mut supplied = arguments.into_iter();
            let mut super_args = Vec::with_capacity(constructor_parameters.len());
            for (parameter, &ty) in constructor_parameters.iter().enumerate() {
                let argument = if default_parameters.contains(&(parameter as u32)) {
                    // The operand standing in for an omitted argument is generated at the
                    // constructor call, the entry's, so it marks the entry's line.
                    let placeholder =
                        ir.add_expr(IrExpr::Const(crate::ir::IrConst::zero_for_value_type(ty)));
                    if entry_line != 0 {
                        ir.set_source_line(placeholder, entry_line);
                    }
                    placeholder
                } else {
                    supplied
                        .next()
                        .ok_or(FirFileLoweringFailure::MissingCallable(entry.declaration))?
                };
                super_args.push(argument);
            }
            if supplied.next().is_some() {
                return Err(FirFileLoweringFailure::MissingCallable(entry.declaration));
            }
            let class = &mut ir.classes[subclass as usize];
            if entry_line != 0 && class.decl_line == 0 {
                class.decl_line = entry_line;
            }
            class.super_arg_prelude = argument_prelude;
            class.super_args = super_args;
            class.super_ctor_params = constructor_parameters;
            class.super_ctor = constructor;
            let subclass_name = class.fq_name_id();
            if !default_parameters.is_empty() {
                ir.super_constructor_default_arguments
                    .insert(subclass_name, default_parameters);
            }
            continue;
        }
        let target = ir
            .classes
            .get_mut(entry.class as usize)
            .and_then(|class| class.enum_entries.get_mut(entry.ordinal as usize))
            .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                entry.declaration,
            ))?;
        target.argument_prelude = argument_prelude;
        target.args = arguments;
        target.constructor_parameter_types = constructor_parameters;
        target.constructor = constructor;
        target.default_parameters = default_parameters;
    }
    Ok(())
}

fn enum_entry_ordinal(
    index: &ResolvedModuleIndex,
    owner: DeclarationId,
    target: DeclarationId,
) -> Option<u32> {
    let mut ordinal = 0u32;
    for &declaration in index.owned_declarations(owner) {
        let anchor = index.declaration_anchor(declaration)?;
        if anchor.kind == DeclarationKind::EnumEntry {
            if declaration == target {
                return Some(ordinal);
            }
            ordinal = ordinal.checked_add(1)?;
        }
    }
    None
}

fn class_for(
    declaration: DeclarationId,
    ir: &IrFile,
) -> Result<crate::ir::ClassId, FirFileLoweringFailure> {
    ir.checked_classifier_classes
        .get(&declaration)
        .or_else(|| ir.checked_enum_entry_classes.get(&declaration))
        .copied()
        .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))
}

fn exactly_one_root(
    roots: Vec<crate::ir::ExprId>,
    declaration: DeclarationId,
) -> Result<crate::ir::ExprId, FirFileLoweringFailure> {
    let [root] = roots.as_slice() else {
        return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
            declaration,
        ));
    };
    Ok(*root)
}

fn effect_block(
    roots: Vec<crate::ir::ExprId>,
    origin: Option<crate::fir::OriginId>,
    ir: &mut IrFile,
) -> crate::ir::ExprId {
    let first = ir.exprs.len();
    let block = ir.add_expr(IrExpr::Block {
        stmts: roots,
        value: None,
    });
    if let Some(cause) = origin {
        for raw in first..ir.exprs.len() {
            ir.fir_origins.insert(
                raw as u32,
                IrNodeOrigin::Synthetic {
                    cause,
                    kind: crate::fir::SyntheticOriginKind::GeneratedControlFlow,
                },
            );
        }
    }
    block
}
