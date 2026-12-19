use crate::fir::{DeclarationId, FirBody, ResolvedModuleIndex};
use crate::ir::{
    IrCheckedArgument, IrCheckedConstructorBody, IrCheckedConstructorTarget, IrCheckedOperation,
    IrConst, IrConstructorAccess, IrConstructorTarget, IrCtorArg, IrExpr, IrFile, IrNodeOrigin,
    IrTypeOp,
};

use super::checked_arguments::{
    materialize_checked_arguments, CheckedArgumentSlot, CheckedArgumentValue,
};
use super::{lower_body_with_context, FileLoweringContext, FirFileLoweringFailure};

#[cfg(test)]
mod enclosing_superclass_capture_tests;

pub(super) fn predeclare_constructors(
    index: &ResolvedModuleIndex,
    source: crate::fir::SourceFileId,
    inline_payload_declarations: &crate::fx_hash::HashSet<DeclarationId>,
    ir: &mut IrFile,
    allow_deferred_body_local: bool,
) -> Result<(), FirFileLoweringFailure> {
    for declaration in super::declarations_for_lowering(index, source, inline_payload_declarations)
    {
        let Some(anchor) = index.declaration_anchor(declaration) else {
            continue;
        };
        if anchor.kind != crate::fir::DeclarationKind::Constructor {
            continue;
        }
        if ir.checked_constructor_bodies.contains_key(&declaration) {
            continue;
        }
        let Some(callable) = index.callable_for_declaration(declaration) else {
            // Actualized-away expect declarations retain diagnostic anchors only.
            continue;
        };
        let signature = index
            .signature(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        let class_declaration =
            anchor
                .owner
                .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                    declaration,
                ))?;
        let class = ir
            .checked_classifier_classes
            .get(&class_declaration)
            .copied();
        if class.is_none()
            && allow_deferred_body_local
            && index
                .declaration_header(class_declaration)
                .is_some_and(|header| {
                    header.flags.has(crate::fir::DeclarationFlags::LOCAL_CLASS)
                        && index.classifier_header(class_declaration).is_none()
                })
        {
            continue;
        }
        let class = class.ok_or(FirFileLoweringFailure::MissingClassifier(class_declaration))?;
        let parameters = signature
            .parameters
            .iter()
            .enumerate()
            .map(|(ordinal, ty)| {
                let name = index
                    .callable_parameter_name(callable.id, ordinal as u32)
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                Ok((name.to_owned(), crate::types::stored_value_ty(ty.get())))
            })
            .collect::<Result<Vec<_>, _>>()?;
        assert!(
            ir.checked_constructor_bodies
                .insert(
                    declaration,
                    IrCheckedConstructorBody {
                        class,
                        ordinal: anchor.sibling,
                        annotations: Default::default(),
                        parameter_annotations: Vec::new(),
                        defaults: vec![None; parameters.len()],
                        parameters,
                        delegation: None,
                        body: None,
                        body_attached: false,
                    },
                )
                .is_none(),
            "a stable constructor is predeclared once"
        );
    }
    Ok(())
}

/// Return the classifier-local ordinal for a constructor parameter declared as one bare class type
/// parameter. Runtime storage may erase that parameter to its bound, but Kotlin metadata must name
/// the declaration parameter itself so a downstream constructor call can infer the class arguments.
pub(super) fn classifier_type_parameter_ordinal(
    index: &ResolvedModuleIndex,
    classifier: DeclarationId,
    parameter: crate::types::Ty,
) -> Option<u32> {
    let semantic_name = parameter.non_null().ty_param_name()?;
    for ordinal in 0.. {
        let identity = index.type_parameter(classifier, ordinal)?;
        if index.type_parameter_semantic_name(identity) == Some(semantic_name) {
            return Some(ordinal);
        }
    }
    unreachable!("the packed type-parameter ordinal space is finite")
}

/// Where a superclass capture prefix value comes from when the subclass's `super(…)` does not
/// spell it.
#[derive(Clone, Copy)]
enum SuperCaptureSupply {
    /// The subclass stores the same closure identity and receives it as its own prefix parameter.
    /// The `u32` is that parameter's field index; the constructor slot is one past it.
    PrefixParameter(u32),
    /// The subclass is an inner class and the value lives on the enclosing instance, which is
    /// already a constructor parameter.
    EnclosingField(EnclosingFieldRead),
}

#[derive(Clone, Copy)]
struct EnclosingFieldRead {
    /// Constructor slot of the enclosing instance (`this` is slot 0).
    slot: u32,
    /// Class that stores the capture.
    class: crate::ir::ClassId,
    /// Field index of the capture on `class`.
    field: u32,
}

/// The constructor parameter that carries an inner class's enclosing instance: its value slot
/// (`this` is slot 0) and the type of that instance.
///
/// Captures are spliced in front of that parameter, so its field index is not its slot. The
/// parameter is the one whose provenance is the enclosing instance.
fn enclosing_instance_parameter(class: &crate::ir::IrClass) -> Option<(u32, crate::types::Ty)> {
    let (index, argument) = class.ctor_args.iter().enumerate().find(|(_, argument)| {
        argument.provenance == crate::ir::IrCtorParameterProvenance::EnclosingInstance
    })?;
    let slot = u32::try_from(index).ok()?.checked_add(1)?;
    Some((slot, argument.ty))
}

/// A superclass capture the inner subclass does not itself hold, read from the enclosing instance.
///
/// The enclosing local class stores that closure under its own field, but both fields carry the
/// receiver-rung identity the checker assigned. Lowering reads that identity from the constructor
/// parameter. It does not compare capture labels: two receivers can share a callable or lambda
/// label, and one receiver can be rendered under more than one label.
fn enclosing_superclass_capture(
    ir: &IrFile,
    class: usize,
    identity: crate::fir::ClassCaptureIdentity,
) -> Option<EnclosingFieldRead> {
    let (slot, outer_ty) = enclosing_instance_parameter(&ir.classes[class])?;
    let outer = outer_ty
        .obj_internal()
        .and_then(|name| ir.class_id_by_name(name))?;
    let field = ir.classes[outer as usize]
        .ctor_args
        .iter()
        .find_map(|argument| {
            (argument.capture_identity == Some(identity))
                .then_some(argument.field_index)
                .flatten()
        })?;
    Some(EnclosingFieldRead {
        slot,
        class: outer,
        field,
    })
}

/// A local class whose SUPERCLASS is a local class with captures passes them on.
///
/// A capturing local class takes its captures as synthetic PREFIX parameters of its constructor,
/// ahead of the ones the source wrote. A subclass's `super(…)` spells only the written ones — the
/// prefix is not in the source and there is no expression there to resolve — so the call was one
/// value short per capture and every backend refused it: the JVM's verifier saw `this` where the
/// capture belonged, and the native generator declined the arity outright. kotlinc compiles these.
///
/// The subclass carries the same captures, because selection records the superclass's as its own
/// (`resolve::local_capture_dependencies`). Each forwarded field retains the superclass capture's
/// stable semantic coordinate, so lowering never joins two constructor prefixes by field spelling.
///
/// An inner class is the exception. Its enclosing local class may already store the same receiver
/// — every local class in an extension or receiver lambda captures that receiver — while the inner
/// constructor's only prefix parameter is the enclosing instance. The super call then reads the
/// field from that parameter. The uninitialized inner instance cannot be the receiver of
/// `getfield`, and giving the inner constructor its own copy of the capture would be a different
/// calling convention. A capture the subclass does hold is still forwarded from its own prefix
/// parameter; the field read fills only an identity that parameter list does not have. Both the
/// enclosing parameter's role and the field's closure identity are recorded on the constructor;
/// the field is never chosen by comparing capture names.
///
/// Only a call that is short by exactly the parent's prefix is filled, whether it reaches the
/// primary constructor or a secondary one. Anything else is a shape this does not understand and
/// is left for the arity check downstream to report.
pub(super) fn finalize_local_superclass_captures(
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    for class in 0..ir.classes.len() {
        let Some(parent) = ir.class_id_by_name(ir.classes[class].superclass) else {
            continue;
        };
        if parent as usize == class {
            continue;
        }
        let prefix_count = ir.classes[parent as usize].constructor_prefix_count;
        let prefix = usize::try_from(prefix_count)
            .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
        if prefix == 0 {
            continue;
        }
        // A primary `super(written…)` is short by the capture prefix. A call to a secondary
        // constructor is short by that same prefix: its JVM `<init>` carries the captures ahead of
        // the parameters the source wrote, and the Kotlin signature the checker recorded does not.
        let target = ir.classes[class].super_ctor;
        let (callee_source_len, callee_prefix) = if target.primary() {
            let parent_args = &ir.classes[parent as usize].ctor_args;
            let actual = u32::try_from(parent_args.len())
                .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
            let source_len = parent_args.len().checked_sub(prefix).ok_or(
                FirFileLoweringFailure::InvalidSuperclassCapturePrefix {
                    class: parent,
                    expected: prefix_count,
                    actual,
                },
            )?;
            (
                source_len,
                parent_args[..prefix]
                    .iter()
                    .map(|argument| argument.ty)
                    .collect::<Vec<_>>(),
            )
        } else {
            let secondary = target
                .ordinal
                .checked_sub(1)
                .and_then(|index| {
                    ir.classes[parent as usize]
                        .secondary_ctors
                        .get(index as usize)
                })
                .ok_or(FirFileLoweringFailure::InvalidSuperclassConstructorTarget {
                    class: parent,
                    target,
                })?;
            if secondary.prefix_params.len() != prefix {
                let actual = u32::try_from(secondary.prefix_params.len())
                    .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
                return Err(FirFileLoweringFailure::InvalidSuperclassCapturePrefix {
                    class: parent,
                    expected: prefix_count,
                    actual,
                });
            }
            (secondary.params.len(), secondary.prefix_params.clone())
        };
        // A class with only secondary constructors keeps the primary `super_args` empty (or sized
        // for a different target). Each of its own `super(…)` delegations is short by the same
        // prefix and has to be filled on its own; skipping the class here left those calls as the
        // source arguments alone (`NoSuchMethodError` on the capture-prefixed `<init>`).
        let apply_primary = ir.classes[class].super_args.len() == callee_source_len;
        let secondary_supers =
            short_secondary_super_delegations(ir, class, parent, prefix, prefix_count)?;
        if !apply_primary && secondary_supers.is_empty() {
            continue;
        }
        let wanted = (0..prefix)
            .map(|field| {
                let field = u32::try_from(field).ok()?;
                Some((
                    *ir.class_capture_identities.get(&(parent, field))?,
                    callee_prefix[field as usize],
                ))
            })
            .collect::<Option<Vec<_>>>();
        let Some(wanted) = wanted else {
            continue;
        };
        let own_prefix = ir.classes[class].constructor_prefix_count as usize;
        let mut supplies = Vec::with_capacity(wanted.len());
        for (identity, _) in &wanted {
            let own = (0..own_prefix).position(|candidate| {
                u32::try_from(candidate).ok().and_then(|candidate| {
                    ir.class_capture_identities.get(&(class as u32, candidate))
                }) == Some(identity)
            });
            if let Some(slot) = own.and_then(|slot| u32::try_from(slot).ok()) {
                supplies.push(SuperCaptureSupply::PrefixParameter(slot));
                continue;
            }
            let Some(read) = enclosing_superclass_capture(ir, class, *identity) else {
                break;
            };
            supplies.push(SuperCaptureSupply::EnclosingField(read));
        }
        if supplies.len() != wanted.len() {
            continue;
        }
        // Slot 0 of a constructor body is `this`, so a prefix parameter is one past its index —
        // the same address `constructor_capture_parameter` reads one by. An enclosing-instance
        // read names that parameter directly: captures spliced ahead of `this$0` make its field
        // index and its parameter slot diverge.
        let shared_parameters = supplies
            .iter()
            .enumerate()
            .filter_map(|(parameter, supply)| {
                let element = match *supply {
                    // A capture handed on to a local superclass may stay fieldless on this class
                    // or fill a shared backing field.
                    SuperCaptureSupply::PrefixParameter(slot) => {
                        constructor_prefix_shared_element(ir, class, slot as usize)
                    }
                    SuperCaptureSupply::EnclosingField(read) => ir
                        .shared_class_capture_fields
                        .get(&(read.class, read.field))
                        .copied(),
                }?;
                Some((parameter as u32, element))
            })
            .collect::<Vec<_>>();
        let arguments: Vec<crate::ir::ExprId> = supplies
            .into_iter()
            .map(|supply| match supply {
                SuperCaptureSupply::PrefixParameter(slot) => {
                    ir.add_expr(IrExpr::GetValue(slot + 1))
                }
                SuperCaptureSupply::EnclosingField(read) => {
                    let receiver = ir.add_expr(IrExpr::GetValue(read.slot));
                    ir.add_expr(IrExpr::GetField {
                        receiver,
                        class: read.class,
                        index: read.field,
                    })
                }
            })
            .collect();
        let parameters: Vec<crate::types::Ty> = wanted.into_iter().map(|(_, ty)| ty).collect();
        if apply_primary {
            for &(parameter, element) in &shared_parameters {
                assert!(
                    ir.shared_super_capture_parameters
                        .insert((class as u32, parameter), element)
                        .is_none(),
                    "one shared capture owns one selected superclass parameter"
                );
            }
            let declaration = &mut ir.classes[class];
            declaration.super_args.splice(0..0, arguments.clone());
            declaration
                .super_ctor_params
                .splice(0..0, parameters.clone());
        }
        for index in secondary_supers {
            let secondary =
                u32::try_from(index).map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
            for &(parameter, element) in &shared_parameters {
                assert!(
                    ir.shared_secondary_super_capture_parameters
                        .insert((class as u32, secondary, parameter), element)
                        .is_none(),
                    "one shared capture owns one selected superclass parameter"
                );
            }
            let constructor = &mut ir.classes[class].secondary_ctors[index];
            if let crate::ir::CtorDelegateTarget::Super { target_params, .. } =
                &mut constructor.delegate
            {
                target_params.splice(0..0, parameters.iter().copied());
            }
            ir.classes[class].secondary_ctors[index]
                .delegate_args
                .splice(0..0, arguments.iter().copied());
        }
    }
    Ok(())
}

/// Secondary `super(…)` delegations of `class` that reach `parent` and are short by exactly its
/// capture prefix. A `this(…)` delegation is the class's own constructor and is not filled here.
fn short_secondary_super_delegations(
    ir: &IrFile,
    class: usize,
    parent: u32,
    prefix: usize,
    prefix_count: u32,
) -> Result<Vec<usize>, FirFileLoweringFailure> {
    let parent_name = ir.classes[parent as usize].fq_name;
    let mut matched = Vec::new();
    for (index, constructor) in ir.classes[class].secondary_ctors.iter().enumerate() {
        let crate::ir::CtorDelegateTarget::Super { owner, target, .. } = &constructor.delegate
        else {
            continue;
        };
        if *owner != parent_name {
            continue;
        }
        let source_len = if target.primary() {
            let parent_args = &ir.classes[parent as usize].ctor_args;
            let actual = u32::try_from(parent_args.len())
                .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
            parent_args.len().checked_sub(prefix).ok_or(
                FirFileLoweringFailure::InvalidSuperclassCapturePrefix {
                    class: parent,
                    expected: prefix_count,
                    actual,
                },
            )?
        } else {
            let secondary = target
                .ordinal
                .checked_sub(1)
                .and_then(|index| {
                    ir.classes[parent as usize]
                        .secondary_ctors
                        .get(index as usize)
                })
                .ok_or(FirFileLoweringFailure::InvalidSuperclassConstructorTarget {
                    class: parent,
                    target: *target,
                })?;
            if secondary.prefix_params.len() != prefix {
                let actual = u32::try_from(secondary.prefix_params.len())
                    .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
                return Err(FirFileLoweringFailure::InvalidSuperclassCapturePrefix {
                    class: parent,
                    expected: prefix_count,
                    actual,
                });
            }
            secondary.params.len()
        };
        if constructor.delegate_args.len() == source_len {
            matched.push(index);
        }
    }
    Ok(matched)
}

pub(super) fn finalize_constructors(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let mut classifiers = ir
        .checked_classifier_classes
        .keys()
        .copied()
        .collect::<Vec<_>>();
    classifiers.sort_by_key(|declaration| declaration.raw());
    for classifier in classifiers {
        let Some(anchor) = index.declaration_anchor(classifier) else {
            continue;
        };
        if anchor.kind != crate::fir::DeclarationKind::Classifier {
            continue;
        }
        let Some(class) = ir.checked_classifier_classes.get(&classifier).copied() else {
            continue;
        };
        let primary = primary_constructor_declaration(index, classifier);
        ir.classes[class as usize].has_primary_ctor = primary.is_some();
        let primary_status = index.constructor_return_value_status(primary.unwrap_or(classifier));
        if primary_status != crate::types::ReturnValueStatus::Unspecified {
            ir.ctor_return_value_statuses
                .insert(ir.classes[class as usize].fq_name, primary_status);
        }
        if let Some(visibility) = primary
            .and_then(|declaration| index.declaration_header(declaration))
            .map(|header| header.visibility)
            .filter(|visibility| *visibility != crate::types::Visibility::Public)
        {
            ir.ctor_visibilities
                .insert(ir.classes[class as usize].fq_name, visibility);
        }
    }

    let mut constructors = ir
        .checked_constructor_bodies
        .iter()
        .filter(|(_, body)| body.body_attached)
        .map(|(declaration, body)| (*declaration, body.clone()))
        .collect::<Vec<_>>();
    // Source order, not map order: it is the order of the emitted constructors and of their
    // entries in the class's Kotlin metadata.
    constructors.sort_by_key(|(declaration, _)| (index.source_order(*declaration), *declaration));
    for (declaration, constructor) in constructors {
        let Some(delegation) = constructor.delegation else {
            let implicit_enum_secondary = constructor.ordinal != 0
                && index
                    .declaration_anchor(declaration)
                    .and_then(|anchor| anchor.owner)
                    .and_then(|owner| index.declaration_header(owner))
                    .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::ENUM));
            if implicit_enum_secondary {
                push_secondary_constructor(
                    index,
                    ir,
                    declaration,
                    constructor,
                    SecondaryConstructorRealization {
                        delegate_prelude: Vec::new(),
                        arguments: Vec::new(),
                        default_parameters: Vec::new(),
                        delegate: crate::ir::CtorDelegateTarget::ImplicitEnumBase,
                        external_target: None,
                    },
                )?;
            }
            continue;
        };
        let (delegation, delegate_prelude) = match ir.expr(delegation) {
            IrExpr::Block {
                stmts,
                value: Some(value),
            } => (*value, stmts.clone()),
            _ => (delegation, Vec::new()),
        };
        let IrExpr::Checked(checked_op) = ir.expr(delegation).clone() else {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ));
        };
        let IrCheckedOperation::ConstructorDelegation {
            target,
            outer_parameter,
            outer_receiver,
            capture_arguments,
            arguments,
            substitutions: _,
        } = *checked_op
        else {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ));
        };
        if outer_receiver.is_some() != outer_parameter.is_some() {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ));
        }
        // Arguments map onto the selected parameters as checked at this delegation; the operand
        // destinations retained for the target are the declaration's own parameters. A module
        // declaration's signature is both; a dependency's generic constructor keeps `T` apart
        // from the specialized `Money` it was selected with.
        let (owner, parameters, declared_parameters, target, external_target, capture_owner) =
            match target {
                IrCheckedConstructorTarget::Module(callable) => {
                    let callable = index
                        .callable(callable)
                        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                    let signature = index
                        .signature(callable.declaration)
                        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                    let classifier = index
                        .enclosing_classifier(callable.declaration)
                        .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
                    let target = module_constructor_target(index, callable.declaration)
                        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                    let parameters = signature
                        .parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>();
                    (
                        classifier.classifier,
                        parameters.clone(),
                        parameters,
                        target,
                        None,
                        ir.checked_classifier_classes
                            .get(&classifier.declaration)
                            .copied(),
                    )
                }
                // A dependency's constructor that checking selected is callable from here: it is not
                // private, and a sealed class's subclasses all live in its own module.
                IrCheckedConstructorTarget::External {
                    declaration,
                    classifier,
                    parameters,
                    declared_parameters,
                } => (
                    classifier,
                    parameters,
                    declared_parameters,
                    IrConstructorTarget::UNRESTRICTED_PRIMARY,
                    Some(crate::ir::IrExternalConstructorTarget::unresolved(
                        declaration,
                    )),
                    None,
                ),
            };
        // kotlinc builds an omitted default's placeholder at the delegating call's offsets.
        let delegation_line = if constructor.ordinal == 0 {
            ir.classes[constructor.class as usize].primary_delegation_line()
        } else {
            ir.secondary_ctor_lines
                .get(&declaration)
                .and_then(crate::ir::IrSecondaryCtorLines::delegation_call_line)
        };
        let (mut arguments, default_parameters) =
            constructor_arguments(arguments, &parameters, ir, declaration, delegation_line)?;
        if declared_parameters.len() != parameters.len() {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ));
        }
        let mut parameters = declared_parameters;
        let outer_shift = u32::from(outer_receiver.is_some());
        if let Some((outer_receiver, outer_parameter)) = outer_receiver.zip(outer_parameter) {
            if constructor.ordinal == 0 {
                let super_call_line = ir.classes[constructor.class as usize]
                    .primary_ctor_lines
                    .super_call_line;
                if super_call_line != 0 && ir.source_line(outer_receiver).is_none() {
                    ir.set_source_line(outer_receiver, super_call_line);
                }
            }
            arguments.insert(0, outer_receiver);
            parameters.insert(0, outer_parameter);
        }
        let capture_shift = project_delegation_captures(
            ir,
            &constructor,
            capture_owner,
            capture_arguments,
            &mut arguments,
            &mut parameters,
            declaration,
        )?;
        let prefix_shift = outer_shift
            .checked_add(capture_shift)
            .ok_or(FirFileLoweringFailure::ValueIdentityOverflow)?;
        if constructor.ordinal == 0 {
            let class = &mut ir.classes[constructor.class as usize];
            if owner == class.fq_name {
                return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                    declaration,
                ));
            }
            // A class extending an alias-actualized `expect` class delegates to the alias target's
            // constructor yet still declares the `expect` class; the backend boundary actualizes it.
            if class.superclass != owner
                && !super::actualizes_expect(index, class.superclass, owner)
            {
                class.superclass = owner;
            }
            class.super_arg_prelude = delegate_prelude;
            class.super_args = arguments;
            class.super_ctor_params = parameters;
            class.super_ctor = target;
            if let Some(external_target) = external_target {
                ir.external_super_constructors
                    .insert(class.fq_name, external_target);
            }
            if !default_parameters.is_empty() {
                ir.super_constructor_default_arguments
                    .insert(class.fq_name, default_parameters);
            }
            if let Some(classifier) = index
                .declaration_anchor(declaration)
                .and_then(|anchor| anchor.owner)
            {
                let forwards = ir
                    .anonymous_super_forwards
                    .iter()
                    .filter(|((owner, _), _)| *owner == classifier)
                    .map(|((_, slot), forward)| (*slot, *forward))
                    .collect::<Vec<_>>();
                let class_index = constructor.class as usize;
                for (slot, (parameter, shells)) in forwards {
                    let index = slot
                        .checked_add(prefix_shift)
                        .ok_or(FirFileLoweringFailure::ValueIdentityOverflow)?
                        as usize;
                    let current = *ir.classes[class_index]
                        .super_args
                        .get(index)
                        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
                    let replacement = rewrite_anonymous_super_forward(
                        ir,
                        current,
                        shells,
                        parameter,
                        declaration,
                    )?;
                    ir.classes[class_index].super_args[index] = replacement;
                }
            }
        } else {
            let class = &ir.classes[constructor.class as usize];
            let own = class.fq_name;
            let delegate = if owner == own {
                crate::ir::CtorDelegateTarget::This {
                    target_params: parameters,
                    target,
                    default_masks: Vec::new(),
                }
            } else {
                crate::ir::CtorDelegateTarget::Super {
                    owner,
                    target_params: parameters,
                    target,
                    default_masks: Vec::new(),
                }
            };
            push_secondary_constructor(
                index,
                ir,
                declaration,
                constructor,
                SecondaryConstructorRealization {
                    delegate_prelude,
                    arguments,
                    default_parameters,
                    delegate,
                    external_target,
                },
            )?;
        }
        ir.exprs[delegation as usize] = IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        };
    }
    push_no_arg_constructors(index, ir);
    Ok(())
}

/// Apply the selected capture operands before ordinary constructor arguments. A complete explicit
/// prefix leaves no missing arity for legacy generated-IR closure-identity inference to fill.
fn project_delegation_captures(
    ir: &mut IrFile,
    constructor: &IrCheckedConstructorBody,
    owner: Option<crate::ir::ClassId>,
    captures: Option<Vec<(crate::ir::ExprId, crate::types::Ty)>>,
    arguments: &mut Vec<crate::ir::ExprId>,
    parameters: &mut Vec<crate::types::Ty>,
    declaration: DeclarationId,
) -> Result<u32, FirFileLoweringFailure> {
    let Some(captures) = captures else {
        return Ok(0);
    };
    let shared = checked_delegation_capture_prefix(ir, owner, &captures, declaration)?;
    let count =
        u32::try_from(captures.len()).map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
    for (parameter, element) in shared {
        if constructor.ordinal == 0 {
            ir.shared_super_capture_parameters
                .insert((constructor.class, parameter), element);
        } else {
            ir.shared_secondary_super_capture_parameters.insert(
                (constructor.class, constructor.ordinal - 1, parameter),
                element,
            );
        }
    }
    arguments.splice(0..0, captures.iter().map(|(value, _)| *value));
    parameters.splice(0..0, captures.iter().map(|(_, ty)| *ty));
    Ok(count)
}

fn constructor_prefix_shared_element(
    ir: &crate::ir::IrFile,
    owner: usize,
    parameter: usize,
) -> Option<crate::types::Ty> {
    let class = &ir.classes[owner];
    let argument = class.ctor_args.get(parameter)?;
    argument
        .field_index
        .and_then(|field| {
            ir.shared_class_capture_fields
                .get(&(owner as u32, field))
                .copied()
        })
        .or_else(|| {
            (parameter < class.constructor_prefix_count as usize
                && argument.provenance == crate::ir::IrCtorParameterProvenance::Capture
                && argument
                    .capture
                    .as_ref()
                    .is_some_and(|capture| capture.shared_cell))
            .then_some(argument.ty)
        })
}

/// Validate a checked local-superclass capture projection against that declaration's actual prefix.
/// The operands already name constructor parameters or other checked sources; no closure-identity
/// inference is allowed to repair an explicit projection with a missing or incompatible operand.
fn checked_delegation_capture_prefix(
    ir: &IrFile,
    owner: Option<crate::ir::ClassId>,
    captures: &[(crate::ir::ExprId, crate::types::Ty)],
    declaration: DeclarationId,
) -> Result<Vec<(u32, crate::types::Ty)>, FirFileLoweringFailure> {
    let owner = owner.ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
        declaration,
    ))?;
    let class = &ir.classes[owner as usize];
    let prefix = class
        .ctor_args
        .get(..class.constructor_prefix_count as usize)
        .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
            declaration,
        ))?;
    let count = prefix
        .iter()
        .take_while(|argument| argument.provenance == crate::ir::IrCtorParameterProvenance::Capture)
        .count();
    if count != captures.len()
        || prefix[count..]
            .iter()
            .any(|argument| argument.provenance == crate::ir::IrCtorParameterProvenance::Capture)
    {
        return Err(FirFileLoweringFailure::InvalidSuperclassCapturePrefix {
            class: owner,
            expected: u32::try_from(count)
                .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?,
            actual: u32::try_from(captures.len())
                .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?,
        });
    }
    let mut shared = Vec::new();
    for (parameter, (argument, &(value, ty))) in prefix.iter().zip(captures).enumerate() {
        if ir.exprs.get(value as usize).is_none() || argument.ty != ty {
            return Err(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ));
        }
        if let Some(element) = constructor_prefix_shared_element(ir, owner as usize, parameter) {
            shared.push((
                u32::try_from(parameter)
                    .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?,
                element,
            ));
        }
    }
    Ok(shared)
}

/// The message of the `@Deprecated(level = HIDDEN)` kotlinc puts on the no-arg constructor.
const NO_ARG_CONSTRUCTOR_HIDDEN_MESSAGE: &str = "No-arg constructor is hidden from direct usage";

/// Build the zero-argument constructor of every class the frontend gave one
/// ([`ResolvedModuleIndex::no_arg_constructor`], kotlinc's no-arg plugin), after the class's
/// declared constructors. It delegates to the superclass constructor the frontend selected, with
/// every parameter's default, and runs no initializer, as
/// kotlinc's `generateNoArgConstructorBody` without `invokeInitializers`. `@Deprecated(HIDDEN)`
/// keeps Kotlin callers from selecting it; `@java.lang.Deprecated` keeps it a public, non-synthetic
/// method Java and frameworks can call.
fn push_no_arg_constructors(index: &ResolvedModuleIndex, ir: &mut IrFile) {
    let mut classifiers = ir
        .checked_classifier_classes
        .iter()
        .filter_map(|(declaration, class)| {
            Some((
                *declaration,
                *class,
                index.no_arg_constructor(*declaration)?.clone(),
            ))
        })
        .collect::<Vec<_>>();
    classifiers.sort_by_key(|(declaration, _, _)| declaration.raw());
    for (classifier, class, superclass_constructor) in classifiers {
        // A selected constructor with parameters defaults every one; kotlinc calls it with all
        // of them omitted, through its defaults constructor.
        let (target, target_params, external_target) = match superclass_constructor {
            crate::fir::NoArgSuperConstructor::Declared(constructor) => {
                let constructor = index.realized_declaration(constructor);
                (
                    module_constructor_target(index, constructor)
                        .expect("a selected source constructor has a published header"),
                    index
                        .signature(constructor)
                        .expect("a selected source constructor has a published signature")
                        .parameters
                        .iter()
                        .map(|parameter| parameter.get())
                        .collect::<Vec<_>>(),
                    None,
                )
            }
            crate::fir::NoArgSuperConstructor::External {
                declaration,
                parameters,
            } => (
                crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                parameters.iter().map(|parameter| parameter.get()).collect(),
                Some(crate::ir::IrExternalConstructorTarget::unresolved(
                    declaration,
                )),
            ),
            crate::fir::NoArgSuperConstructor::Unrestricted => (
                crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                Vec::new(),
                None,
            ),
        };
        let delegate_args = target_params
            .iter()
            .map(|parameter| {
                ir.add_expr(IrExpr::Const(crate::ir::IrConst::zero_for_value_type(
                    *parameter,
                )))
            })
            .collect::<Vec<_>>();
        let default_parameters = (0..target_params.len())
            .map(|parameter| {
                u32::try_from(parameter).expect("a constructor has fewer than u32::MAX parameters")
            })
            .collect::<Vec<_>>();
        // kotlinc generates it in FIR: after every member the class declares and before the
        // members lowering generates (a data class's `componentN`, `copy`, …). It takes the last
        // declared member's place, and the member schedule keeps it after that member.
        let source_order = index
            .owned_declarations(classifier)
            .iter()
            .copied()
            .filter(|declaration| {
                !index
                    .declaration_header(*declaration)
                    .is_some_and(|header| {
                        header
                            .flags
                            .has(crate::fir::DeclarationFlags::COMPILER_GENERATED)
                    })
            })
            .filter_map(|declaration| index.source_order(declaration))
            .chain(index.source_order(classifier))
            .max()
            .unwrap_or(u32::MAX - 1);
        let owner = &ir.classes[class as usize];
        let superclass = owner.superclass;
        let own = owner.fq_name;
        // kotlinc maps the delegation to where the class declaration starts (its annotations
        // included) and the return to the declaration's last line.
        let (declaration_line, end_line) = (owner.decl_start_line, owner.decl_end_line);
        let ordinal = u32::try_from(owner.secondary_ctors.len())
            .expect("a class has fewer than u32::MAX constructors");
        let deprecated = crate::ir::RetainedAnnotation {
            retention: crate::types::AnnotationRetention::Runtime,
            annotation: crate::ir::AppliedAnnotation {
                written_order: None,
                internal: crate::types::type_name("kotlin/Deprecated"),
                values: vec![
                    (
                        "message".to_string(),
                        crate::ir::AnnoValue::Const(crate::ir::IrConst::String(
                            NO_ARG_CONSTRUCTOR_HIDDEN_MESSAGE.into(),
                        )),
                    ),
                    (
                        "level".to_string(),
                        crate::ir::AnnoValue::enum_entry(
                            crate::types::type_name("kotlin/DeprecationLevel"),
                            "HIDDEN".to_string(),
                        ),
                    ),
                ],
            },
            facts: crate::types::AnnotationSemanticFacts {
                deprecated_hidden: true,
                deprecated_error: false,
                optional_expectation: false,
            },
        };
        ir.classes[class as usize]
            .secondary_ctors
            .push(crate::ir::IrSecondaryCtor {
                annotations: crate::ir::DeclarationAnnotations::new(vec![deprecated]),
                parameter_annotations: Vec::new(),
                source_order,
                lines: crate::ir::IrSecondaryCtorLines::default(),
                prefix_params: Vec::new(),
                params: Vec::new(),
                declared_spellings: Default::default(),
                named_params: Vec::new(),
                metadata_visibility: Some(crate::types::Visibility::Public),
                return_value_status: Default::default(),
                generated_debug:
                    crate::ir::IrGeneratedDeclarationDebug::declaration_line_with_fallthrough(
                        declaration_line,
                        end_line,
                    ),
                vararg_index: None,
                defaults: Vec::new(),
                delegate_prelude: Vec::new(),
                delegate_args,
                default_parameters,
                body: None,
                delegate: crate::ir::CtorDelegateTarget::Super {
                    owner: superclass,
                    target_params,
                    target,
                    default_masks: Vec::new(),
                },
                synthetic: false,
                platform_visible: true,
                vc_params: false,
                param_checks: Vec::new(),
            });
        if let Some(external_target) = external_target {
            ir.external_secondary_super_constructors
                .insert((own, ordinal), external_target);
        }
        ir.record_generated_secondary_constructor(
            class,
            crate::ir::IrSecondaryConstructorRole::NoArg,
            ordinal,
        );
    }
}

struct SecondaryConstructorRealization {
    delegate_prelude: Vec<crate::ir::ExprId>,
    arguments: Vec<crate::ir::ExprId>,
    default_parameters: Vec<u32>,
    delegate: crate::ir::CtorDelegateTarget,
    external_target: Option<crate::ir::IrExternalConstructorTarget>,
}

fn push_secondary_constructor(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    declaration: DeclarationId,
    constructor: IrCheckedConstructorBody,
    realization: SecondaryConstructorRealization,
) -> Result<(), FirFileLoweringFailure> {
    let SecondaryConstructorRealization {
        delegate_prelude,
        mut arguments,
        default_parameters,
        mut delegate,
        external_target,
    } = realization;
    let class = &ir.classes[constructor.class as usize];
    let own = class.fq_name;
    let owner = index
        .declaration_anchor(declaration)
        .and_then(|anchor| anchor.owner)
        .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?;
    let classifier_context_count = index
        .classifier_header(owner)
        .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?
        .context_parameters
        .len();
    let prefix_count = usize::try_from(class.constructor_prefix_count)
        .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
    let prefix_params = class
        .ctor_args
        .get(..prefix_count)
        .ok_or(FirFileLoweringFailure::MissingClassifier(declaration))?
        .iter()
        .map(|argument| argument.ty)
        .collect();
    if let crate::ir::CtorDelegateTarget::This { target_params, .. } = &mut delegate {
        if arguments.len() < classifier_context_count
            || target_params.len() < classifier_context_count
        {
            return Err(FirFileLoweringFailure::MissingCallable(declaration));
        }
        arguments.drain(..classifier_context_count);
        target_params.drain(..classifier_context_count);
    }
    let secondary_ordinal =
        u32::try_from(ir.classes[constructor.class as usize].secondary_ctors.len())
            .map_err(|_| FirFileLoweringFailure::ValueIdentityOverflow)?;
    let callable = index
        .callable_for_declaration(declaration)
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    let vararg_index = (classifier_context_count..constructor.parameters.len())
        .find(|ordinal| {
            index
                .callable_parameter(callable.id, *ordinal as u32)
                .is_some_and(|parameter| parameter.flags().is_vararg())
        })
        .map(|ordinal| ordinal - classifier_context_count);
    let named_params = constructor
        .parameters
        .into_iter()
        .skip(classifier_context_count)
        .collect::<Vec<_>>();
    let defaults = constructor
        .defaults
        .into_iter()
        .skip(classifier_context_count)
        .collect::<Vec<_>>();
    let class_is_sealed = ir.classes[constructor.class as usize].is_sealed;
    ir.classes[constructor.class as usize]
        .secondary_ctors
        .push(crate::ir::IrSecondaryCtor {
            annotations: constructor.annotations,
            parameter_annotations: constructor.parameter_annotations,
            source_order: index
                .source_order(declaration)
                .ok_or(FirFileLoweringFailure::MissingSourceOrder(declaration))?,
            // Source syntax is never visible here; the declaration metadata handoff recorded this
            // constructor's own line against its stable declaration.
            lines: ir
                .secondary_ctor_lines
                .get(&declaration)
                .cloned()
                .unwrap_or_default(),
            prefix_params,
            params: named_params.iter().map(|(_, ty)| *ty).collect(),
            declared_spellings: index
                .declaration_spellings(declaration)
                .cloned()
                .unwrap_or_default(),
            named_params,
            metadata_visibility: Some(
                index
                    .declaration_header(declaration)
                    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?
                    .visibility
                    .constructor_of(class_is_sealed),
            ),
            return_value_status: index.constructor_return_value_status(declaration),
            generated_debug: crate::ir::IrGeneratedDeclarationDebug::None,
            vararg_index,
            defaults,
            delegate_prelude,
            delegate_args: arguments,
            default_parameters,
            body: constructor.body,
            delegate,
            synthetic: false,
            platform_visible: false,
            vc_params: false,
            param_checks: Vec::new(),
        });
    if let Some(external_target) = external_target {
        ir.external_secondary_super_constructors
            .insert((own, secondary_ordinal), external_target);
    }
    Ok(())
}

/// A construction-site forward is already a value. Spilling it inside the anonymous constructor
/// would replace the parameter record with a temporary and leave the bind with nothing to rewrite.
pub(super) fn is_forwarded_super_argument(ir: &IrFile, mut expression: crate::ir::ExprId) -> bool {
    loop {
        match ir.expr(expression) {
            IrExpr::ForwardedSuperArgument { .. } => return true,
            IrExpr::TypeOp { arg, .. } | IrExpr::NotNullAssert { operand: arg, .. } => {
                expression = *arg;
            }
            _ => return false,
        }
    }
}

/// Bind one frontend-recorded anonymous super forward to its synthetic constructor parameter.
/// Source casts and not-null assertions stay in the anonymous constructor; implicit coercions are
/// not source operators and are descended through without consuming a shell. Any other expression
/// is a real argument and is left untouched by failing the bind instead of being replaced.
fn rewrite_anonymous_super_forward(
    ir: &mut IrFile,
    expression: crate::ir::ExprId,
    shells: u8,
    parameter: u32,
    declaration: crate::fir::DeclarationId,
) -> Result<crate::ir::ExprId, FirFileLoweringFailure> {
    let parameter_value = parameter
        .checked_add(1)
        .ok_or(FirFileLoweringFailure::ValueIdentityOverflow)?;
    let forward = |ir: &mut IrFile| ir.add_expr(IrExpr::GetValue(parameter_value));
    if shells == 0 {
        return match ir.expr(expression) {
            IrExpr::ForwardedSuperArgument { .. } => Ok(forward(ir)),
            _ => Err(FirFileLoweringFailure::MissingCallable(declaration)),
        };
    }
    let node = ir.expr(expression).clone();
    match node {
        IrExpr::TypeOp { op, arg, .. } => {
            let next = if op == IrTypeOp::ImplicitCoercion {
                shells
            } else {
                shells.saturating_sub(1)
            };
            let arg = rewrite_anonymous_super_forward(ir, arg, next, parameter, declaration)?;
            Ok(ir.add_expr(ir.expr(expression).clone().with_arg(arg)))
        }
        IrExpr::NotNullAssert { operand, check } => {
            let operand = rewrite_anonymous_super_forward(
                ir,
                operand,
                shells.saturating_sub(1),
                parameter,
                declaration,
            )?;
            Ok(ir.add_expr(IrExpr::NotNullAssert { operand, check }))
        }
        IrExpr::ForwardedSuperArgument { .. } => Ok(forward(ir)),
        _ => Err(FirFileLoweringFailure::MissingCallable(declaration)),
    }
}

fn constructor_arguments(
    arguments: Vec<IrCheckedArgument>,
    parameters: &[crate::types::Ty],
    ir: &mut IrFile,
    declaration: DeclarationId,
    delegation_line: Option<u32>,
) -> Result<(Vec<crate::ir::ExprId>, Vec<u32>), FirFileLoweringFailure> {
    let slots = materialize_checked_arguments(
        &arguments,
        parameters.len(),
        |parameter| Some(parameter as usize),
        |_, argument| match argument {
            CheckedArgumentValue::Expression(value)
            | CheckedArgumentValue::VarargElement { value, .. } => Some(value),
        },
    )
    .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    let mut defaults = Vec::new();
    let arguments = slots
        .into_iter()
        .enumerate()
        .map(|(parameter, slot)| match slot {
            CheckedArgumentSlot::Expression(value) => Some(value),
            CheckedArgumentSlot::Vararg {
                array_type,
                elements,
                spreads,
                source_line,
            } => Some(super::checked_arguments::vararg_value(
                ir,
                array_type,
                elements,
                spreads,
                source_line,
            )),
            CheckedArgumentSlot::Default(ordinal) => {
                defaults.push(ordinal);
                let placeholder = ir.add_expr(IrExpr::Const(
                    crate::ir::IrConst::zero_for_value_type(*parameters.get(parameter)?),
                ));
                if let Some(line) = delegation_line {
                    ir.set_source_line(placeholder, line);
                }
                Some(placeholder)
            }
            CheckedArgumentSlot::Missing => None,
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    Ok((arguments, defaults))
}

/// Attach each source primary-constructor property parameter to the exact backing field selected by
/// property lowering. Constructors arrive before property realization, so this runs immediately after
/// `finalize_properties`; stable parameter/property ordinals and `PropertyId` layouts provide the edge
/// without matching a source name or assuming fields are leading/contiguous.
pub(super) fn finalize_constructor_field_indices(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let mut edges = Vec::new();
    let mut pre_super = Vec::new();
    for (property_id, property) in &ir.checked_properties {
        if !property
            .flags
            .has(crate::fir::DeclarationFlags::PROPERTY_PARAMETER)
        {
            continue;
        }
        let anchor = index.declaration_anchor(property.declaration).ok_or(
            FirFileLoweringFailure::MissingProperty(property.declaration),
        )?;
        let Some(crate::ir::IrLocalPropertyLayout::Member {
            class,
            backing_field: Some(field),
            ..
        }) = ir.local_property_layouts.get(property_id)
        else {
            return Err(FirFileLoweringFailure::MissingProperty(
                property.declaration,
            ));
        };
        let prefix = ir.classes[*class as usize].constructor_prefix_count;
        let parameter = prefix
            .checked_add(anchor.sibling)
            .ok_or(FirFileLoweringFailure::ValueIdentityOverflow)?;
        edges.push((*class, parameter, *field, property.declaration));
    }
    for (class, parameter, field, declaration) in edges {
        let owner = ir.classes[class as usize].fq_name_id();
        let default = ir
            .class_ctor_defaults_name(owner)
            .and_then(|defaults| defaults.get(parameter as usize))
            .copied()
            .flatten()
            .and_then(|expression| {
                checked_default_constant(
                    ir,
                    expression,
                    ir.classes[class as usize].fields[field as usize].ty,
                )
            });
        let argument = ir.classes[class as usize]
            .ctor_args
            .get_mut(parameter as usize)
            .ok_or(FirFileLoweringFailure::MissingProperty(declaration))?;
        if !argument.is_field {
            return Err(FirFileLoweringFailure::MissingProperty(declaration));
        }
        argument.field_index = Some(field);
        ir.classes[class as usize].fields[field as usize].default = default;
        // A full value subclass initializes constructor properties before invoking its value
        // superclass, whose initializer can dispatch to overrides that read those properties.
        // A class that extends `Any` uses ordinary constructor-property ordering.
        let full_value = index
            .declaration_anchor(declaration)
            .and_then(|anchor| anchor.owner)
            .and_then(|owner| index.declaration_header(owner))
            .is_some_and(|header| header.flags.has(crate::fir::DeclarationFlags::FULL_VALUE));
        if full_value && ir.classes[class as usize].superclass != crate::types::wk::any() {
            pre_super.push((class, parameter, field));
        }
    }
    // Property iteration order is not declaration order. Stores still all run before `super`,
    // but parameter order keeps the constructor layout stable.
    pre_super.sort();
    for (class, parameter, field) in pre_super {
        let slots = &mut ir.classes[class as usize].pre_super_param_fields;
        if !slots.contains(&(parameter, field)) {
            slots.push((parameter, field));
        }
    }
    Ok(())
}

/// Recover the constant value of a checked constructor default after its explicit FIR conversions
/// have been lowered. This does not evaluate source syntax: only a constant and the already-selected
/// representation coercions around it are admissible.
pub(super) fn checked_default_constant(
    ir: &IrFile,
    expression: u32,
    target: crate::types::Ty,
) -> Option<IrConst> {
    let constant = match ir.expr(expression) {
        IrExpr::Const(constant) => constant.clone(),
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => checked_default_constant(ir, *arg, target)?,
        _ => return None,
    };
    Some(match (target.non_null(), constant) {
        (crate::types::Ty::Byte | crate::types::Ty::UByte, IrConst::Int(value)) => {
            IrConst::Byte(value as i8)
        }
        (crate::types::Ty::Short | crate::types::Ty::UShort, IrConst::Int(value)) => {
            IrConst::Short(value as i16)
        }
        (crate::types::Ty::Long | crate::types::Ty::ULong, IrConst::Int(value)) => {
            IrConst::Long(value as i64)
        }
        (crate::types::Ty::Float, IrConst::Int(value)) => IrConst::Float(value as f32),
        (crate::types::Ty::Float, IrConst::Long(value)) => IrConst::Float(value as f32),
        (crate::types::Ty::Double, IrConst::Int(value)) => IrConst::Double(value as f64),
        (crate::types::Ty::Double, IrConst::Long(value)) => IrConst::Double(value as f64),
        (crate::types::Ty::Double, IrConst::Float(value)) => IrConst::Double(value as f64),
        (_, constant) => constant,
    })
}

pub(super) fn accept_constructor_body(
    declaration: DeclarationId,
    body: FirBody,
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
    local_callables: &mut FileLoweringContext,
) -> Result<(), FirFileLoweringFailure> {
    let default_fragment = body.is_default_fragment();
    let constructor_capture_parameter_count = body.constructor_capture_parameter_count() as usize;
    let anchor = index.declaration_anchor(declaration).ok_or(
        FirFileLoweringFailure::UnsupportedCallableOwner(declaration),
    )?;
    let class_declaration =
        anchor
            .owner
            .ok_or(FirFileLoweringFailure::UnsupportedCallableOwner(
                declaration,
            ))?;
    let class = ir
        .checked_classifier_classes
        .get(&class_declaration)
        .copied()
        .ok_or(FirFileLoweringFailure::MissingClassifier(class_declaration))?;
    if default_fragment {
        let lowered = lower_body_with_context(body, index, ir, local_callables)
            .map_err(FirFileLoweringFailure::Body)?;
        if !lowered.roots.is_empty()
            || lowered.implicit_return
            || lowered.result_type.is_some()
            || lowered.defaults.is_empty()
        {
            return Err(FirFileLoweringFailure::ResultTypeMismatch(declaration));
        }
        let constructor = ir
            .checked_constructor_bodies
            .get_mut(&declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        if constructor.defaults.iter().any(Option::is_some) {
            let callable = index
                .callable_for_declaration(declaration)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
            return Err(FirFileLoweringFailure::DuplicateBody(callable.id));
        }
        for (parameter, value) in lowered.defaults {
            let Some(slot) = constructor.defaults.get_mut(parameter as usize) else {
                return Err(FirFileLoweringFailure::MissingCallable(declaration));
            };
            *slot = Some(value);
        }
        crate::trace_compiler!(
            "lower",
            "attach constructor signature defaults declaration={declaration:?} defaults={:?}",
            constructor.defaults,
        );
        let defaults = constructor.defaults.clone();
        if anchor.sibling == 0 {
            let class = &ir.classes[class as usize];
            // Every capture is a prefix parameter, stored or not, so the field count is not the
            // prefix: a capture only constructor code reads has no field.
            let synthetic_prefix_count = if class.is_inner_class {
                class.ctor_args.len().saturating_sub(defaults.len())
            } else {
                class.constructor_prefix_count as usize
            };
            let mut physical_defaults = vec![None; synthetic_prefix_count];
            physical_defaults.extend(defaults);
            let owner = class.fq_name_id();
            ir.insert_class_ctor_defaults_name(owner, physical_defaults);
        }
        return Ok(());
    }
    if ir
        .checked_constructor_bodies
        .get(&declaration)
        .is_some_and(|constructor| constructor.body_attached)
    {
        let callable = index
            .callable_for_declaration(declaration)
            .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
        return Err(FirFileLoweringFailure::DuplicateBody(callable.id));
    }

    let callable = index
        .callable_for_declaration(declaration)
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    let signature = index
        .signature(declaration)
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    let parameter_count = index.callable_parameter_name_count(callable.id);
    if parameter_count != signature.parameters.len() {
        return Err(FirFileLoweringFailure::MissingCallable(declaration));
    }
    let parameters = signature
        .parameters
        .iter()
        .enumerate()
        .map(|(ordinal, ty)| {
            let name = index
                .callable_parameter_name(callable.id, ordinal as u32)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
            Ok((name.to_owned(), crate::types::stored_value_ty(ty.get())))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let semantic_parameters = signature
        .parameters
        .iter()
        .map(|parameter| parameter.get())
        .collect::<Vec<_>>();
    let parameter_facts = (0..parameters.len())
        .map(|ordinal| {
            index
                .callable_parameter(callable.id, ordinal as u32)
                .ok_or(FirFileLoweringFailure::MissingCallable(declaration))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let origin = body
        .roots()
        .first()
        .and_then(|root| body.statement(*root))
        .map(|statement| statement.origin);
    let lowered = lower_body_with_context(body, index, ir, local_callables)
        .map_err(FirFileLoweringFailure::Body)?;
    if lowered.result_type.is_some() || lowered.implicit_return {
        return Err(FirFileLoweringFailure::ResultTypeMismatch(declaration));
    }

    let root_block = lowered.root_block;
    let mut roots = lowered.roots.into_vec();
    let delegation = roots
        .first()
        .copied()
        .filter(|expression| match ir.expr(*expression) {
            IrExpr::Checked(checked_op) if let IrCheckedOperation::ConstructorDelegation { .. } = &**checked_op => true,
            IrExpr::Block {
                value: Some(value), ..
            } => matches!(
                ir.expr(*value),
                IrExpr::Checked(checked_op) if matches!(&**checked_op, IrCheckedOperation::ConstructorDelegation { .. })
            ),
            _ => false,
        })
        .inspect(|_| {
            roots.remove(0);
        });
    let body = if roots.is_empty() {
        None
    } else {
        // The body's exact checked root scope, when it has one, stays live through the return.
        // Do not rediscover that semantic boundary from the lowered expression shape.
        ir.callable_scopes.extend(root_block);
        let first = ir.exprs.len();
        let block = ir.add_expr(IrExpr::Block {
            stmts: roots,
            value: None,
        });
        ir.callable_scopes.insert(block);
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
        Some(block)
    };
    let mut defaults = ir
        .checked_constructor_bodies
        .get(&declaration)
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?
        .defaults
        .clone();
    for (parameter, value) in lowered.defaults {
        let Some(slot) = defaults.get_mut(parameter as usize) else {
            return Err(FirFileLoweringFailure::MissingCallable(declaration));
        };
        *slot = Some(value);
    }
    if anchor.sibling == 0 {
        let mut physical_defaults = Vec::new();
        let class = &mut ir.classes[class as usize];
        class.init_body = body;
        let classifier_header = index
            .classifier_header(class_declaration)
            .ok_or(FirFileLoweringFailure::MissingClassifier(class_declaration))?;
        let classifier_flags = index
            .declaration_header(class_declaration)
            .ok_or(FirFileLoweringFailure::MissingClassifier(class_declaration))?
            .flags;
        let classifier_context_count = classifier_header.context_parameters.len();
        // `constructor_capture_parameter_count` is the physical prefix visible while lowering the
        // constructor body: local captures plus an implicit enclosing instance for an inner class.
        // An ordinary inner class does not publish that enclosing instance as a Kotlin constructor
        // value parameter. Named local classifiers publish lifted captures as real classifier
        // properties in their common-IR shape. Anonymous objects are different: their stable
        // declaration has no source constructor parameter list, so the lifted entries duplicate
        // the fields already installed from checked capture facts and must not be appended again.
        // Keep these coordinates separate so neither an implicit outer nor a named local capture
        // hides the first source `val`/`var` parameter.
        let published_capture_parameter_count =
            if classifier_flags.has(crate::fir::DeclarationFlags::ANONYMOUS_OBJECT) {
                constructor_capture_parameter_count.saturating_sub(usize::from(
                    classifier_flags.has(crate::fir::DeclarationFlags::INNER),
                ))
            } else {
                0
            };
        let semantic_prefix_count = published_capture_parameter_count + classifier_context_count;
        // A script class keeps each constructor parameter in a field of its own, beside the
        // template's copy that the script body reads.
        let script = classifier_flags.has(crate::fir::DeclarationFlags::SCRIPT);
        let declared_arguments = parameters
            .iter()
            .zip(&semantic_parameters)
            .zip(&parameter_facts)
            .skip(semantic_prefix_count)
            .map(|(((name, ty), semantic_ty), parameter)| {
                let flags = parameter.flags();
                let script_field = (script && !flags.is_property()).then(|| {
                    let field = u32::try_from(class.fields.len()).expect("too many class fields");
                    class.fields.push(
                        crate::ir::IrField::new(name.clone(), *ty)
                            .with_is_final(true)
                            .with_is_private(false),
                    );
                    field
                });
                IrCtorArg {
                    name: Some(name.clone()),
                    context_kind: crate::types::ContextParameterKind::None,
                    ty: *ty,
                    declared_ty: Some(*semantic_ty),
                    is_field: flags.is_property() || script_field.is_some(),
                    field_index: script_field,
                    has_default: flags.has_default(),
                    is_vararg: flags.is_vararg(),
                    type_param: (!flags.is_vararg())
                        .then(|| {
                            classifier_type_parameter_ordinal(
                                index,
                                class_declaration,
                                *semantic_ty,
                            )
                        })
                        .flatten(),
                    check: None,
                    anonymous_super_forward: None,
                    capture: None,
                    provenance: crate::ir::IrCtorParameterProvenance::Value,
                    capture_identity: None,
                }
            })
            .collect::<Vec<_>>();
        let synthetic_prefix_count = class.constructor_prefix_count as usize;
        if class.is_anonymous_object && synthetic_prefix_count != 0 {
            if class.ctor_args.len() != synthetic_prefix_count || !declared_arguments.is_empty() {
                crate::trace_compiler!(
                    "capture",
                    "anonymous constructor mismatch declaration={class_declaration:?} prepared={:?} declared={:?} prefix={synthetic_prefix_count}",
                    class.ctor_args,
                    declared_arguments,
                );
                return Err(FirFileLoweringFailure::MissingClassifier(class_declaration));
            }
            // Pass 1 publishes an anonymous object's stable synthetic constructor with no capture
            // parameters: ordinary captures are a Pass-2 body fact. `prepare_captured_class` has
            // now installed those fields and the complete constructor ABI from checked FIR, so the
            // declaration signature must still be empty and must not be appended here.
        } else if synthetic_prefix_count != 0 {
            if class.ctor_args.len() != synthetic_prefix_count {
                return Err(FirFileLoweringFailure::MissingClassifier(class_declaration));
            }
            class.ctor_args.extend(declared_arguments);
        } else {
            class.ctor_args = declared_arguments;
        }
        if script {
            class
                .ctor_args
                .extend(crate::ir::IrClass::script_receiver_arguments(
                    classifier_header,
                ));
        }
        if defaults.iter().any(Option::is_some) {
            physical_defaults.resize(synthetic_prefix_count, None);
            physical_defaults.extend(defaults.iter().skip(semantic_prefix_count).copied());
        }
        if !physical_defaults.is_empty() {
            let owner = class.fq_name_id();
            ir.insert_class_ctor_defaults_name(owner, physical_defaults);
        }
    }
    let constructor = ir
        .checked_constructor_bodies
        .get_mut(&declaration)
        .ok_or(FirFileLoweringFailure::MissingCallable(declaration))?;
    constructor.class = class;
    constructor.ordinal = anchor.sibling;
    constructor.parameters = parameters;
    constructor.defaults = defaults;
    constructor.delegation = delegation;
    constructor.body = body;
    constructor.body_attached = true;
    Ok(())
}

/// The declaration facts of a selected module constructor: its place among its class's constructors, and
/// who may call it, from its class's kind and modality and its declared visibility. Every source
/// constructor of a sealed class is restricted, whatever its modifier says: Kotlin makes an
/// unmodified one `protected` and rejects a public one. An enum class's constructors are private,
/// whatever their modifier says. `None` when a header is missing, which a checked selection never
/// leaves.
pub(super) fn module_constructor_target(
    index: &ResolvedModuleIndex,
    constructor: DeclarationId,
) -> Option<IrConstructorTarget> {
    let ordinal = index.declaration_anchor(constructor)?.sibling;
    let classifier = index.enclosing_classifier(constructor)?;
    let visibility = index.declaration_header(constructor)?.visibility;
    let flags = index.declaration_header(classifier.declaration)?.flags;
    let access = if flags.has(crate::fir::DeclarationFlags::SEALED) {
        IrConstructorAccess::SealedClass
    } else if flags.has(crate::fir::DeclarationFlags::ENUM)
        || visibility == crate::types::Visibility::Private
    {
        IrConstructorAccess::Private
    } else {
        IrConstructorAccess::Unrestricted
    };
    Some(IrConstructorTarget { ordinal, access })
}

/// The primary constructor `classifier` declares: its constructor at place 0.
pub(super) fn primary_constructor_declaration(
    index: &ResolvedModuleIndex,
    classifier: DeclarationId,
) -> Option<DeclarationId> {
    index
        .owned_declarations(classifier)
        .iter()
        .copied()
        .find(|declaration| {
            index
                .declaration_anchor(*declaration)
                .is_some_and(|constructor| {
                    constructor.kind == crate::fir::DeclarationKind::Constructor
                        && constructor.sibling == 0
                })
        })
}
