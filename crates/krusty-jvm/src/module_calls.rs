use crate::property_realizations::PropertyRealizations;
use krusty::fir::{CallableId, PropertyId};
use krusty::ir::{
    Callee, ExprId, IrCheckedOperation, IrClassifierKind, IrExpr, IrFile, IrFunction,
    IrModuleProperty, IrModuleSource, IrStaticPlacement, JvmAccessorSide,
};
use krusty::jvm::inline::PropertyAccess;
use krusty::types::TypeName;

use super::file_facades::{FacadeClass, FileClasses};

use super::default_call_operands::{DefaultCallOperand, DefaultCallOperands, DefaultedDeclaration};

#[cfg(test)]
mod tests;

mod relocated_super_calls;
mod super_accessors;
pub(super) use super_accessors::SuperAccessors;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ModuleRealizationTarget {
    Callable(CallableId),
    DependencyCallable(krusty::fir::ExternalCallableId),
    Property(PropertyId),
    Classifier(TypeName),
    Function(krusty::ir::FunId),
    Static(u32),
}

fn super_accessor_parameter_identities(
    ir: &IrFile,
    callables: &krusty::backend::CheckedBackendCallables,
    owner: TypeName,
    kind: krusty::ir::IrSuperCallKind,
    declaration: Option<krusty::fir::ResolvedFunctionOverrideTarget>,
    param_count: usize,
) -> Result<Vec<krusty::ir::IrParameterIdentity>, ModuleRealizationTarget> {
    let mut identities = Vec::with_capacity(param_count + 1);
    identities.push(krusty::ir::IrParameterIdentity::generated(
        krusty::ir::IrGeneratedParameterRole::HolderReceiver,
        None,
    ));
    let push_resolved =
        |identities: &mut Vec<krusty::ir::IrParameterIdentity>,
         resolved: &krusty::fir::ResolvedParameterIdentity| {
            let mut converted = krusty::ir::IrParameterIdentity::resolved(resolved);
            converted.provenance = krusty::ir::IrParameterProvenance::CompilerGenerated;
            identities.push(converted);
        };
    match (kind, declaration) {
        (_, Some(krusty::fir::ResolvedFunctionOverrideTarget::Module(callable_id))) => {
            let target_identities = ir
                .referenced_module_callables
                .get(&callable_id)
                .map(|callable| &*callable.parameter_identities)
                .or_else(|| {
                    ir.checked_callable_functions
                        .get(&callable_id)
                        .and_then(|&fid| ir.function_parameter_identities(fid))
                })
                .ok_or(ModuleRealizationTarget::Callable(callable_id))?;
            if target_identities.len() != param_count {
                return Err(ModuleRealizationTarget::Callable(callable_id));
            }
            identities.extend(target_identities.iter().cloned().map(|mut identity| {
                identity.provenance = krusty::ir::IrParameterProvenance::CompilerGenerated;
                identity
            }));
        }
        (_, Some(krusty::fir::ResolvedFunctionOverrideTarget::External(external_id))) => {
            let callable = callables
                .callable(external_id)
                .ok_or(ModuleRealizationTarget::DependencyCallable(external_id))?;
            if callable.parameter_identities.len() != param_count {
                return Err(ModuleRealizationTarget::DependencyCallable(external_id));
            }
            for identity in &callable.parameter_identities {
                push_resolved(&mut identities, identity);
            }
        }
        (krusty::ir::IrSuperCallKind::PropertyGetter(property), None) => {
            if param_count != 0 {
                return Err(ModuleRealizationTarget::Property(property));
            }
        }
        (krusty::ir::IrSuperCallKind::PropertySetter(property), None) => {
            let record = ir
                .referenced_module_properties
                .get(&property)
                .ok_or(ModuleRealizationTarget::Property(property))?;
            if !record.context_parameters.is_empty()
                || record.extension_receiver.is_some()
                || param_count != 1
            {
                return Err(ModuleRealizationTarget::Property(property));
            }
            let setter_identity = record
                .setter_parameter
                .as_ref()
                .ok_or(ModuleRealizationTarget::Property(property))?;
            push_resolved(&mut identities, setter_identity);
        }
        (krusty::ir::IrSuperCallKind::Function, None) => {
            if param_count != 0 {
                return Err(ModuleRealizationTarget::Classifier(owner));
            }
        }
    }
    Ok(identities)
}

fn jvm_field_access(
    property: &IrModuleProperty,
    facades: &[FacadeClass],
) -> Option<PropertyAccess> {
    let (owner, is_static) = jvm_field_storage(property, facades)?;
    Some(PropertyAccess::Field {
        owner,
        name: property.name.clone(),
        descriptor: krusty::jvm::names::type_descriptor(krusty::jvm::physical_type::ir_ty_to_jvm(
            &property.ty,
        )),
        is_static,
    })
}

/// The class and staticness of the field a module property is realized as, when `@JvmField`
/// makes its storage the declaration's JVM surface.
pub(super) fn jvm_field_storage(
    property: &IrModuleProperty,
    facades: &[FacadeClass],
) -> Option<(TypeName, bool)> {
    // A `companion { … }` block member is a static of the classifier that declared the block,
    // whatever kind of classifier encloses it: an interface's block field is a public static
    // field of the interface. Its checked receiver is that declaring class, not an extension
    // receiver.
    let block_class = match property.placement {
        IrStaticPlacement::CompanionBlock { declaring_class } => Some(declaring_class),
        IrStaticPlacement::Package => None,
    };
    if !crate::property_realizations::jvm_field_eligible(
        &property.annotations,
        property.visibility,
        property.flags,
        block_class.is_none() && property.extension_receiver.is_some(),
        !property.context_parameters.is_empty(),
    ) {
        return None;
    }
    let (owner, is_static) = if let Some(declaring_class) = block_class {
        (declaring_class, true)
    } else if let Some(outer) = property.companion_owner {
        (outer, true)
    } else if let Some(owner) = property.owner {
        if owner_is_jvm_interface(property) && !owner_is_singleton(property) {
            return None;
        }
        (owner, owner_is_singleton(property))
    } else {
        (
            static_owner(property.placement, property.source, facades)?,
            true,
        )
    };
    Some((owner, is_static))
}

/// The class whose instance field a module member property is realized as, when `@JvmField`
/// makes its storage the declaration's JVM surface: the instance case of [`jvm_field_storage`].
pub(super) fn instance_jvm_field_owner(property: &IrModuleProperty) -> Option<TypeName> {
    // An instance field never lives on a facade, so no facade can be named.
    jvm_field_storage(property, &[]).and_then(|(owner, is_static)| (!is_static).then_some(owner))
}

pub(super) fn owner_is_jvm_interface(property: &IrModuleProperty) -> bool {
    matches!(
        property.owner_kind,
        Some(IrClassifierKind::Interface | IrClassifierKind::Annotation)
    )
}

/// Whether the owner of a static call is a JVM interface, so that the call is named through an
/// interface method reference: a class of this file (a plugin's static `serializer()` on an
/// interface), or the declaring classifier of a module callable (a sibling file's `foo$default`).
pub(super) fn static_owner_is_jvm_interface(
    ir: &IrFile,
    owner: TypeName,
    target: Option<CallableId>,
) -> bool {
    let module_owner_is_interface = target
        .and_then(|target| ir.referenced_module_callables.get(&target))
        .is_some_and(|callable| {
            matches!(
                callable.owner_kind,
                Some(IrClassifierKind::Interface | IrClassifierKind::Annotation)
            )
        });
    module_owner_is_interface
        || ir
            .classes
            .iter()
            .any(|class| class.is_interface && class.fq_name_id() == owner)
}

/// The JVM name of a module property's accessor: the `@JvmName` that lands on it (written on the
/// accessor or targeted with `@get:`/`@set:`), else Kotlin's accessor convention. An annotation
/// member's getter is the member itself.
pub(super) fn module_property_accessor_name(
    property: &IrModuleProperty,
    setter: bool,
) -> Result<String, ()> {
    if let Some(written) = module_property_written_accessor_name(property, setter)? {
        return Ok(written.to_owned());
    }
    Ok(if setter {
        krusty::names::property_setter_name(&property.name)
    } else if property.owner_kind == Some(IrClassifierKind::Annotation) {
        property.name.clone()
    } else {
        krusty::names::property_getter_name(&property.name)
    })
}

/// The `@JvmName` written for a module property's accessor, if any.
pub(super) fn module_property_written_accessor_name(
    property: &IrModuleProperty,
    setter: bool,
) -> Result<Option<&str>, ()> {
    header_jvm_name(if setter {
        &property.setter_annotations
    } else {
        &property.getter_annotations
    })
}

fn owner_is_singleton(property: &IrModuleProperty) -> bool {
    property.owner_kind == Some(IrClassifierKind::Object)
}

/// The JVM name a `@JvmName` among `annotations` writes: its constant string argument.
pub(super) fn header_jvm_name(
    annotations: &[krusty::ir::IrHeaderAnnotation],
) -> Result<Option<&str>, ()> {
    let Some(annotation) = annotations
        .iter()
        .find(|annotation| annotation.identity == krusty::types::wk::jvm_name())
    else {
        return Ok(None);
    };
    let name = annotation
        .string_arguments
        .first()
        .map(Box::as_ref)
        .filter(|name| !name.is_empty())
        .ok_or(())?;
    Ok(Some(name))
}

pub(super) fn applied_jvm_name(
    annotations: Option<&krusty::ir::DeclarationAnnotations>,
) -> Result<Option<&str>, ()> {
    let Some(annotation) = annotations.and_then(|annotations| {
        annotations
            .applications()
            .find(|annotation| annotation.internal == krusty::types::wk::jvm_name())
    }) else {
        return Ok(None);
    };
    let name = annotation
        .values
        .iter()
        .find_map(|(parameter, value)| {
            (parameter == "name")
                .then_some(value)
                .or_else(|| (annotation.values.len() == 1).then_some(value))
        })
        .and_then(|value| match value {
            krusty::ir::AnnoValue::Const(krusty::ir::IrConst::String(value)) => value.as_str(),
            _ => None,
        })
        .filter(|name| !name.is_empty())
        .ok_or(())?;
    Ok(Some(name))
}

/// A compiler-default accessor has no function to rename, so its `@JvmName` (written on the
/// accessor or through `@get:`/`@set:`) becomes the accessor's JVM name on the declaration. A
/// source-written accessor is an ordinary function, which [`realize_declared_function_names`]
/// renames.
fn realize_default_accessor_names(ir: &mut IrFile) -> Result<(), ModuleRealizationTarget> {
    let mut property_names = Vec::new();
    for class in &ir.classes {
        let failure = ModuleRealizationTarget::Classifier(class.fq_name);
        for (index, property) in (0u32..).zip(&class.properties) {
            let annotations = &property.accessor_annotations;
            let getter = applied_jvm_name(Some(&annotations.getter)).map_err(|()| failure)?;
            let setter = applied_jvm_name(Some(&annotations.setter)).map_err(|()| failure)?;
            if let Some(getter) = getter.filter(|_| property.getter.is_none()) {
                property_names.push((
                    class.fq_name,
                    index,
                    JvmAccessorSide::Getter,
                    getter.to_owned(),
                ));
            }
            if let Some(setter) = setter.filter(|_| property.setter.is_none()) {
                property_names.push((
                    class.fq_name,
                    index,
                    JvmAccessorSide::Setter,
                    setter.to_owned(),
                ));
            }
        }
    }
    for (class, index, side, name) in property_names {
        ir.set_jvm_property_accessor_name(class, index, side, name);
    }
    let mut names = Vec::new();
    for (index, storage) in ir.statics.iter().enumerate() {
        let Some(annotations) = ir.static_accessor_annotations(index as u32) else {
            continue;
        };
        let failure = ModuleRealizationTarget::Static(index as u32);
        let getter = applied_jvm_name(Some(&annotations.getter))
            .map_err(|()| failure)?
            .filter(|_| storage.accessors.getter == krusty::ir::IrStaticAccessor::Default);
        let setter = applied_jvm_name(Some(&annotations.setter))
            .map_err(|()| failure)?
            .filter(|_| storage.accessors.setter == krusty::ir::IrStaticAccessor::Default);
        if getter.is_some() || setter.is_some() {
            names.push((index, getter.map(str::to_owned), setter.map(str::to_owned)));
        }
    }
    for (index, getter, setter) in names {
        if let Some(getter) = getter {
            ir.set_jvm_static_accessor_name(index as u32, JvmAccessorSide::Getter, getter);
        }
        if let Some(setter) = setter {
            ir.set_jvm_static_accessor_name(index as u32, JvmAccessorSide::Setter, setter);
        }
    }
    Ok(())
}

fn realize_declared_function_names(ir: &mut IrFile) -> Result<(), ModuleRealizationTarget> {
    let mut names = Vec::new();
    for (&function, annotations) in &ir.function_annotations {
        let physical = applied_jvm_name(Some(annotations))
            .map_err(|()| ModuleRealizationTarget::Function(function))?;
        if let Some(physical) = physical {
            let source_name = ir
                .facts(function)
                .source_name
                .as_ref()
                .cloned()
                .ok_or(ModuleRealizationTarget::Function(function))?;
            names.push((function, source_name, physical.to_owned()));
        }
    }
    let mut reference_names = Vec::new();
    for (class, declaration) in ir.classes.iter().enumerate() {
        let Some(reference) = declaration.func_ref.as_ref() else {
            continue;
        };
        let Some(target) = reference.module_target else {
            continue;
        };
        let callable = ir
            .referenced_module_callables
            .get(&target)
            .ok_or(ModuleRealizationTarget::Callable(target))?;
        if let Some(physical) = header_jvm_name(&callable.annotations)
            .map_err(|()| ModuleRealizationTarget::Callable(target))?
        {
            reference_names.push((class, physical.to_owned()));
        }
    }
    for (function, source_name, name) in names {
        debug_assert_eq!(ir.facts(function).source_name.as_ref(), Some(&source_name));
        let declaration = ir
            .functions
            .get_mut(function as usize)
            .ok_or(ModuleRealizationTarget::Function(function))?;
        declaration.name = name;
    }
    for (class, name) in reference_names {
        ir.classes[class]
            .func_ref
            .as_mut()
            .expect("a collected function-reference realization must remain present")
            .call_name = name;
    }
    Ok(())
}

/// Materialize Kotlin/JVM's default bridge operands from one checked semantic call. Common IR
/// carries only supplied arguments plus omitted parameter ordinals; mask words, zero placeholders,
/// and the marker are exclusively JVM ABI. `parameters` are the real method's; `stub_boxed` names
/// each one the `$default` stub takes boxed instead.
pub(super) fn realize_default_arguments(
    ir: &mut IrFile,
    mut parameters: Vec<krusty::types::Ty>,
    arguments: Vec<ExprId>,
    defaults: &[u32],
    extension_receiver_parameter: Option<u32>,
    stub_boxed: &[(usize, krusty::types::Ty)],
) -> Option<(Vec<krusty::types::Ty>, Vec<ExprId>, Vec<DefaultCallOperand>)> {
    if defaults.is_empty() {
        return None;
    }
    if defaults.windows(2).any(|pair| pair[0] >= pair[1])
        || defaults
            .iter()
            .any(|parameter| *parameter as usize >= parameters.len())
    {
        return None;
    }
    let logical_count = parameters
        .len()
        .checked_sub(usize::from(extension_receiver_parameter.is_some()))?;
    let mut masks = vec![0i32; logical_count.div_ceil(32).max(1)];
    let mut supplied = arguments.into_iter();
    let mut physical = Vec::with_capacity(parameters.len() + masks.len() + 1);
    let mut plan = Vec::with_capacity(parameters.len() + masks.len() + 1);
    for (parameter, ty) in parameters.iter().copied().enumerate() {
        let parameter = u32::try_from(parameter).ok()?;
        let logical = match extension_receiver_parameter {
            Some(receiver) if parameter > receiver => Some(parameter - 1),
            Some(receiver) if parameter == receiver => None,
            _ => Some(parameter),
        };
        if defaults.contains(&parameter) {
            let logical = logical?;
            masks[logical as usize / 32] |= 1i32 << (logical % 32);
            // A defaulted non-null type parameter bounded by a JVM primitive is that primitive on
            // the real method and the JDK wrapper on `$default`. The omitted slot is the primitive
            // zero; emission boxes it with `valueOf`, which is what kotlinc writes even though the
            // stub overwrites the slot when the mask bit is set.
            let stub = stub_boxed
                .iter()
                .find_map(|&(index, stub)| (index == parameter as usize).then_some(stub))
                .unwrap_or(ty);
            let placeholder_ty =
                super::default_parameter_representation::omitted_placeholder_ty(ty, stub);
            let placeholder = super::default_parameter_representation::boxed_scalar_zero(
                ir,
                ty,
                stub,
                super::value_classes::box_callee,
            )
            .unwrap_or_else(|| {
                ir.add_expr(IrExpr::Const(krusty::ir::IrConst::zero_for_value_type(
                    placeholder_ty,
                )))
            });
            physical.push(placeholder);
            plan.push(DefaultCallOperand::synthesized_default(
                placeholder,
                logical,
            ));
        } else {
            let argument = supplied.next()?;
            physical.push(argument);
            plan.push(match logical {
                Some(parameter) => DefaultCallOperand::supplied_parameter(argument, parameter),
                None => DefaultCallOperand::supplied(argument),
            });
        }
    }
    for &(parameter, boxed) in stub_boxed {
        *parameters.get_mut(parameter)? = boxed;
    }
    if supplied.next().is_some() {
        return None;
    }
    for mask in &masks {
        let word = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Int(*mask)));
        physical.push(word);
        plan.push(DefaultCallOperand::synthesized_abi(word));
    }
    let marker = ir.add_expr(IrExpr::Const(krusty::ir::IrConst::Null));
    physical.push(marker);
    plan.push(DefaultCallOperand::synthesized_abi(marker));
    parameters.extend(std::iter::repeat_n(krusty::types::Ty::Int, masks.len()));
    parameters.push(krusty::types::Ty::obj("java/lang/Object"));
    Some((parameters, physical, plan))
}

/// The operand plan of a call already lowered to a static member's `$default` stub, whose operands
/// are the receiver, one per declared parameter, the mask words and the marker. The omitted
/// ordinals the lowering recorded mark the placeholders.
fn static_stub_plan(
    ir: &IrFile,
    function: krusty::ir::FunId,
    args: &[ExprId],
    omitted: &[u32],
) -> Option<Vec<DefaultCallOperand>> {
    let declared = ir.functions.get(function as usize)?.params.len();
    let extension = usize::from(ir.extension_receiver_fns.contains(&function));
    let logical = declared.checked_sub(1 + extension)?;
    let words = logical.div_ceil(32).max(1);
    let suffix = args.len().checked_sub(words + 1)?;
    if suffix != declared {
        return None;
    }
    let mut plan = vec![DefaultCallOperand::supplied(args[0])];
    for (position, &operand) in args[1..suffix].iter().enumerate() {
        let parameter = position
            .checked_sub(extension)
            .map(|logical| logical as u32);
        plan.push(match parameter {
            None => DefaultCallOperand::supplied(operand),
            Some(parameter) if omitted.contains(&parameter) => {
                DefaultCallOperand::synthesized_default(operand, parameter)
            }
            Some(parameter) => DefaultCallOperand::supplied_parameter(operand, parameter),
        });
    }
    plan.extend(
        args[suffix..]
            .iter()
            .map(|&word| DefaultCallOperand::synthesized_abi(word)),
    );
    Some(plan)
}

/// The physical parameter types, operands and operand plan of a call that omits arguments.
type RealizedDefaults = (Vec<krusty::types::Ty>, Vec<ExprId>, Vec<DefaultCallOperand>);

fn realize_local_default_arguments(
    ir: &mut IrFile,
    function: krusty::ir::FunId,
    defaults: &[u32],
    args: Vec<ExprId>,
) -> Result<RealizedDefaults, ModuleRealizationTarget> {
    let parameters = ir
        .functions
        .get(function as usize)
        .ok_or(ModuleRealizationTarget::Function(function))?
        .params
        .clone();
    let stub_boxed = ir
        .default_stub_boxed_params
        .get(&function)
        .cloned()
        .unwrap_or_default();
    let extension_receiver_parameter = ir.extension_receiver_fns.contains(&function).then(|| {
        u32::try_from(ir.declared_parameters(function).context_count)
            .expect("too many context parameters")
    });
    realize_default_arguments(
        ir,
        parameters,
        args,
        defaults,
        extension_receiver_parameter,
        &stub_boxed,
    )
    .ok_or(ModuleRealizationTarget::Function(function))
}

/// Materialize checked default omissions after representation lowering has finalized every JVM
/// parameter carrier. This is deliberately separate from [`realize`]: stable module containers and
/// declaration names can be selected before value-class lowering, while masks, zero placeholders,
/// and marker operands must use the resulting physical parameter types.
pub(super) fn realize_default_calls(
    ir: &mut IrFile,
    file_classes: &FileClasses,
    facade: TypeName,
    default_call_operands: &mut DefaultCallOperands,
) -> Result<(), ModuleRealizationTarget> {
    for raw in 0..ir.exprs.len() {
        let replacement = match ir.exprs[raw].clone() {
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::LocalWithDefaults {
                function, defaults, ..
            } = &**call_callee =>
            {
                let (_, args, plan) =
                    realize_local_default_arguments(ir, *function, defaults, args)?;
                // A top-level call that inlines the function's compiled body passes the masks of
                // its `$default` stub, which is the body kotlinc inlines.
                if ir.compiled_inline_call(raw as ExprId).is_some() {
                    ir.record_default_stub_call(raw as ExprId, false);
                    let declared = &ir.functions[*function as usize];
                    let declaration = DefaultedDeclaration {
                        owner: facade,
                        name: declared.name.clone(),
                        descriptor: krusty::jvm::method_descriptors::ir_method_desc(
                            &declared.params,
                            &declared.ret,
                        ),
                    };
                    default_call_operands.record_declaration(raw as ExprId, declaration);
                }
                Some((
                    IrExpr::Call {
                        callee: Box::new(Callee::LocalDefault(*function)),
                        dispatch_receiver,
                        args,
                    },
                    plan,
                ))
            }
            // A member call that omits arguments and inlines the member's compiled body passes the
            // masks of its `$default` stub, which is the body kotlinc inlines.
            IrExpr::MethodCall {
                class,
                index,
                receiver,
                args,
                ..
            } if ir.compiled_inline_call(raw as ExprId).is_some()
                && args.iter().any(Option::is_none) =>
            {
                let function = *ir
                    .classes
                    .get(class as usize)
                    .and_then(|class| class.methods.get(index as usize))
                    .ok_or(ModuleRealizationTarget::Function(0))?;
                let failure = ModuleRealizationTarget::Function(function);
                let owner = ir.classes[class as usize].fq_name;
                let target = ir.declared_callable(function).ok_or(failure)?;
                let defaults = args
                    .iter()
                    .enumerate()
                    .filter(|(_, argument)| argument.is_none())
                    .map(|(parameter, _)| parameter as u32)
                    .collect::<Vec<_>>();
                let supplied = args.into_iter().flatten().collect();
                let (mut params, mut args, mut plan) =
                    realize_local_default_arguments(ir, function, &defaults, supplied)?;
                // A named object's `@JvmStatic` member has a static stub that takes no receiver; the
                // object value is the instance the stub's defaults read.
                let receiver_first =
                    super::ir_emit::jvm_static_members::singleton_static_owner(ir, function)
                        .is_none();
                if receiver_first {
                    params.insert(0, krusty::types::Ty::obj_name(owner));
                    args.insert(0, receiver);
                    plan.insert(0, DefaultCallOperand::supplied(receiver));
                } else if !super::ir_emit::jvm_static_members::receiver_is_inert(ir, receiver) {
                    return Err(failure);
                }
                ir.record_default_stub_call(raw as ExprId, receiver_first);
                let name = format!("{}$default", ir.functions[function as usize].name);
                let ret = ir.functions[function as usize].ret;
                default_call_operands.record_declaration(
                    raw as ExprId,
                    DefaultedDeclaration {
                        owner,
                        name: ir.functions[function as usize].name.clone(),
                        descriptor: krusty::jvm::method_descriptors::ir_method_desc(
                            &ir.functions[function as usize].params,
                            &ret,
                        ),
                    },
                );
                Some((
                    IrExpr::Call {
                        callee: Box::new(Callee::CrossFile {
                            facade: owner,
                            name,
                            params,
                            ret,
                            module_target: Some(target),
                            module_default_call: true,
                        }),
                        dispatch_receiver: None,
                        args,
                    },
                    plan,
                ))
            }
            // A value-class member call lowered to its static `-impl$default` that inlines the
            // member's compiled body passes the masks of that stub, which are the constants it
            // already carries; the plan names the operands they fill.
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver: None,
                ref args,
            } if ir.static_default_stub_omissions(raw as ExprId).is_some() => {
                let Callee::Static { owner, .. } = &**call_callee else {
                    unreachable!("guarded by the arm");
                };
                let function = ir
                    .compiled_inline_call(raw as ExprId)
                    .expect("guarded by the arm");
                let failure = ModuleRealizationTarget::Function(function);
                let omitted = ir
                    .static_default_stub_omissions(raw as ExprId)
                    .expect("guarded by the arm")
                    .to_vec();
                let plan = static_stub_plan(ir, function, args, &omitted).ok_or(failure)?;
                let declared = &ir.functions[function as usize];
                let declaration = DefaultedDeclaration {
                    owner: *owner,
                    name: declared.name.clone(),
                    descriptor: krusty::jvm::method_descriptors::ir_method_desc(
                        &declared.params,
                        &declared.ret,
                    ),
                };
                default_call_operands.record_declaration(raw as ExprId, declaration);
                let target = ir.declared_callable(function);
                ir.record_realized_member_target(raw as ExprId, Some(function), target);
                default_call_operands.record(raw as ExprId, plan);
                continue;
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::ClassStaticWithDefaults {
                owner,
                function,
                defaults,
            } = &**call_callee =>
            {
                let (_, args, plan) =
                    realize_local_default_arguments(ir, *function, defaults, args)?;
                // A static member (a value class's `-impl`) that inlines its compiled body passes
                // the masks of its `$default` stub; the receiver is already its first operand.
                if ir.compiled_inline_call(raw as ExprId).is_some() {
                    ir.record_default_stub_call(raw as ExprId, false);
                    let declared = &ir.functions[*function as usize];
                    let declaration = DefaultedDeclaration {
                        owner: *owner,
                        name: declared.name.clone(),
                        descriptor: krusty::jvm::method_descriptors::ir_method_desc(
                            &declared.params,
                            &declared.ret,
                        ),
                    };
                    default_call_operands.record_declaration(raw as ExprId, declaration);
                }
                Some((
                    IrExpr::Call {
                        callee: Box::new(Callee::ClassStaticDefault {
                            owner: *owner,
                            function: *function,
                        }),
                        dispatch_receiver,
                        args,
                    },
                    plan,
                ))
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::ModuleWithDefaults {
                target,
                default_provider,
                name,
                params,
                ret,
                defaults,
                dispatch_receiver_ty,
                extension_receiver_parameter,
            } = &**call_callee =>
            {
                let failure = ModuleRealizationTarget::Callable(*target);
                let callable = ir
                    .referenced_module_callables
                    .get(target)
                    .cloned()
                    .ok_or(failure)?;
                let krusty::fir::ResolvedFunctionOverrideTarget::Module(default_provider) =
                    default_provider
                else {
                    return Err(failure);
                };
                let provider = ir
                    .referenced_module_callables
                    .get(default_provider)
                    .cloned()
                    .ok_or(ModuleRealizationTarget::Callable(*default_provider))?;
                if callable.flags.has(krusty::fir::DeclarationFlags::INLINE) {
                    ir.module_inline_calls.insert(raw as ExprId);
                }
                let physical_name = header_jvm_name(&provider.annotations)
                    .map_err(|()| failure)?
                    .unwrap_or(name)
                    .to_owned();
                let owner = match provider.owner {
                    Some(owner) => owner,
                    None => call_owner(provider.placement, provider.source, file_classes)
                        .ok_or(failure)?,
                };
                let stub_boxed = provider
                    .default_parameters
                    .iter()
                    .filter_map(|&parameter| {
                        let declared = *provider.parameters.get(parameter)?;
                        let boxed =
                            super::value_classes::provider_default_stub_value_class_box(ir, declared)
                                .or_else(|| {
                                    let physical = *params.get(parameter)?;
                                    super::default_parameter_representation::primitive_bounded_type_parameter(
                                        physical,
                                    )
                                    .map(|(_, boxed)| boxed)
                                })?;
                        Some((parameter, boxed))
                    })
                    .collect::<Vec<_>>();
                let (mut params, mut args, mut plan) = realize_default_arguments(
                    ir,
                    params.to_vec(),
                    args,
                    defaults,
                    *extension_receiver_parameter,
                    &stub_boxed,
                )
                .ok_or(failure)?;
                // The stub's operands are the declaration's parameters, omitted ones included, after
                // the receiver it takes first.
                let mut declared_parameters = provider.parameters.to_vec();
                // A named object's `@JvmStatic` member has a static stub that takes no receiver.
                let static_member =
                    super::ir_emit::jvm_static_members::module_singleton_static_owner(
                        ir,
                        *default_provider,
                    )
                    .is_some();
                // The static stub takes no receiver and initializes the object itself. A receiver
                // that runs code stays on the call, which evaluates and discards it first.
                let mut discarded_receiver = None;
                match dispatch_receiver {
                    Some(receiver) if static_member => {
                        discarded_receiver =
                            (!super::ir_emit::jvm_static_members::receiver_is_inert(ir, receiver))
                                .then_some(receiver);
                    }
                    Some(receiver) => {
                        let receiver_ty = dispatch_receiver_ty.ok_or(failure)?;
                        params.insert(0, receiver_ty);
                        declared_parameters.insert(0, receiver_ty);
                        args.insert(0, receiver);
                        plan.insert(0, DefaultCallOperand::supplied(receiver));
                    }
                    None if dispatch_receiver_ty.is_some() => return Err(failure),
                    None => {}
                }
                ir.call_declared_params
                    .insert(raw as ExprId, declared_parameters.into_boxed_slice());
                Some((
                    IrExpr::Call {
                        callee: Box::new(Callee::CrossFile {
                            facade: owner,
                            name: format!("{physical_name}$default"),
                            params,
                            ret: *ret,
                            module_target: Some(*default_provider),
                            module_default_call: true,
                        }),
                        dispatch_receiver: discarded_receiver,
                        args,
                    },
                    plan,
                ))
            }
            _ => None,
        };
        if let Some((replacement, plan)) = replacement {
            ir.exprs[raw] = replacement;
            default_call_operands.record(raw as ExprId, plan);
        }
    }
    Ok(())
}

/// Realize checked semantic `super` dispatch as the JVM's physical non-virtual call. This is a
/// separate pass because compiler plugins add checked declarations after the streaming frontend
/// has completed, while the backend must remain the sole owner of descriptors and invocation
/// opcodes.
pub(super) fn realize_super_calls(
    ir: &mut IrFile,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    callables: &krusty::backend::CheckedBackendCallables,
    property_realizations: &mut PropertyRealizations,
    accessors: &mut SuperAccessors,
    jvm_default: crate::ir_emit::JvmDefaultMode,
) -> Result<(), ModuleRealizationTarget> {
    let relocated = relocated_super_calls::find(ir);
    for raw in 0..ir.exprs.len() {
        // `super` dispatch: the checker fixed the supertype declaration, so only the PHYSICAL
        // descriptor is left to choose, and that is a JVM ABI decision derived from the semantic
        // parameter and physical result types.
        let IrExpr::Call {
            callee,
            dispatch_receiver,
            args,
        } = ir.exprs[raw].clone()
        else {
            continue;
        };
        let Callee::Super {
            qualifier,
            owner,
            dispatch_owner,
            enclosing_dispatch,
            kind,
            name,
            params,
            ret,
            interface,
            realization,
            descriptor,
            declaration,
            delegated_results,
            defaults,
            source_member,
        } = *callee
        else {
            continue;
        };
        // The selected declaration's checked parameters are the call's declared vector unless
        // lowering already published one for it.
        ir.call_declared_params
            .entry(raw as ExprId)
            .or_insert_with(|| params.clone().into_boxed_slice());
        // Its declared result likewise: a value class whose carrier is `Any` is told apart from a
        // generic result only by that declaration.
        ir.call_declared_ret.entry(raw as ExprId).or_insert(ret);
        // The current-module declaration a realized call keeps as its source. A dependency
        // declaration whose ordinary descriptor is not a legal nonvirtual entry (a legacy
        // interface body) names its holder: realize the selected declaration there, as a
        // receiver-first static. Resolution keeps the declaration it selected.
        let (source, external) = match declaration {
            Some(krusty::fir::ResolvedFunctionOverrideTarget::Module(callable)) => {
                (Some(callable), None)
            }
            Some(krusty::fir::ResolvedFunctionOverrideTarget::External(external)) => {
                (None, Some(external))
            }
            None => (None, None),
        };
        let holder = match external {
            Some(target) => callables
                .callable(target)
                .ok_or(ModuleRealizationTarget::DependencyCallable(target))?
                .nonvirtual_realization
                .clone(),
            None => None,
        };
        // A holder static is public, so `super@Outer` from an inner class calls it directly
        // with the outer receiver; only a real nonvirtual dispatch needs the outer accessor.
        let through_accessor =
            (enclosing_dispatch || relocated.contains(&(raw as ExprId))) && holder.is_none();
        let (owner, descriptor, realization) = match holder {
            Some(holder) => (
                holder.owner,
                holder.descriptor,
                krusty::libraries::MemberRealization::Direct {
                    pass_receiver: true,
                },
            ),
            None => (owner, descriptor, realization),
        };
        if !defaults.is_empty() {
            return Err(source.map_or(
                ModuleRealizationTarget::Classifier(owner),
                ModuleRealizationTarget::Callable,
            ));
        }
        // The accessor's own name, as selection resolved it. Property accessors are published
        // accessor-shaped now — `getValue`/`setValue`, the same shape a dependency provider
        // publishes — so rebuilding `get`/`set` from it here named `getGetValue`, which no
        // class declares: `super<Base>@Outer.value` died at its first read with a
        // `NoSuchMethodError`. `kind` remains the semantic fact for targets that need it;
        // nothing about the JVM spelling is derived from it.
        if let (krusty::ir::IrSuperCallKind::PropertyGetter(property), None) =
            (kind, &delegated_results)
        {
            property_realizations.record_super_getter(raw as ExprId, property);
        }
        let boxed_result = delegated_results
            .as_ref()
            .filter(|_| !ir.suspend_calls.contains_key(&(raw as ExprId)))
            .and_then(crate::override_results::boxed_forwarder_result);
        // A class that inherits the selected declaration as a specialized default answers the
        // call with its typed forwarder; its erased entry is a bridge back to that forwarder.
        let specialized = match (declaration, interface, &realization) {
            (Some(declaration), false, krusty::libraries::MemberRealization::Dispatch) => {
                crate::inherited_default_realization::specialized_super_entry(
                    ir,
                    callables,
                    owner,
                    declaration,
                    jvm_default,
                )
            }
            _ => None,
        };
        let (name, descriptor, source) = match specialized {
            // An interface-delegation forwarder has a signature of its own, by which it is named,
            // and is no realization of the selected declaration either. A property's accessor is
            // named by its declared signature: no callable of its own identifies it.
            _ if delegated_results.is_some()
                || (descriptor.is_empty() && kind != krusty::ir::IrSuperCallKind::Function) =>
            {
                let (name, descriptor) = crate::value_classes::member_entry(
                    ir,
                    &name,
                    &ir.call_declared_params[&(raw as ExprId)],
                    &ret,
                    ir.suspend_calls.contains_key(&(raw as ExprId)),
                );
                (name, descriptor, None)
            }
            // A value-class-specialized forwarder is not the selected declaration's own
            // realization: it no longer names that declaration as its source, and its
            // arguments and result are represented for the substituted signature.
            Some(crate::inherited_default_realization::SpecializedSuperEntry {
                name,
                descriptor,
                value_class_signature: Some((parameters, result)),
            }) => {
                ir.call_declared_params.insert(raw as ExprId, parameters);
                ir.call_declared_ret.insert(raw as ExprId, result);
                (name, descriptor, None)
            }
            Some(specialized) => (specialized.name, specialized.descriptor, source),
            None if descriptor.is_empty() => {
                // Another file's declaration is renamed by its own value-class pass, so this file
                // names it by the declared signature. This file's is renamed with its declaration.
                let elsewhere = source
                    .filter(|callable| !ir.checked_callable_functions.contains_key(callable))
                    .and_then(|callable| ir.referenced_module_callables.get(&callable));
                let entry = match elsewhere {
                    Some(callable) => {
                        let physical = header_jvm_name(&callable.annotations)
                            .map_err(|()| ModuleRealizationTarget::Classifier(owner))?
                            .unwrap_or(&name);
                        let (mangled, descriptor) = crate::value_classes::member_entry(
                            ir,
                            physical,
                            &ir.call_declared_params[&(raw as ExprId)],
                            &ret,
                            ir.suspend_calls.contains_key(&(raw as ExprId)),
                        );
                        (mangled != name).then_some((mangled, descriptor))
                    }
                    None => None,
                };
                let (name, descriptor) = entry.unwrap_or_else(|| {
                    let name = source
                        .filter(|_| kind == krusty::ir::IrSuperCallKind::Function)
                        .and_then(|callable| ir.checked_callable_functions.get(&callable))
                        .map_or(name, |&function| {
                            ir.functions[function as usize].name.clone()
                        });
                    (name, krusty::jvm::names::method_descriptor(&params, ret))
                });
                (name, descriptor, source)
            }
            None => (name, descriptor, source),
        };
        let accessed_property = match kind {
            krusty::ir::IrSuperCallKind::PropertyGetter(target) => Some((target, false)),
            krusty::ir::IrSuperCallKind::PropertySetter(target) => Some((target, true)),
            krusty::ir::IrSuperCallKind::Function => None,
        }
        .filter(|_| delegated_results.is_none())
        .map(
            |(target, write)| krusty::ir::IrModuleMemberAccess::Property {
                target,
                write,
                selected_parameters: params.clone().into_boxed_slice(),
            },
        );
        if through_accessor {
            let selected = SuperAccessors::select(
                ir,
                classifiers,
                super_accessors::AccessorRequest {
                    parent: dispatch_owner,
                    qualifier,
                    invocation_owner: owner,
                    kind,
                    declaration,
                    interface,
                    direct_receiver: match realization {
                        krusty::libraries::MemberRealization::Dispatch => None,
                        krusty::libraries::MemberRealization::Direct { pass_receiver } => {
                            Some(pass_receiver)
                        }
                        _ => return Err(ModuleRealizationTarget::Classifier(owner)),
                    },
                    parameters: &params,
                    result: ret,
                    descriptor: &descriptor,
                },
            )?;
            let function = if let Some(function) = accessors.existing(&selected) {
                function
            } else {
                let class = ir
                    .classes
                    .iter()
                    .position(|class| class.fq_name_id() == dispatch_owner)
                    .ok_or(ModuleRealizationTarget::Classifier(dispatch_owner))?;
                let decl_line = ir.classes[class].decl_line;
                let parameter_identities = super_accessor_parameter_identities(
                    ir,
                    callables,
                    owner,
                    kind,
                    declaration,
                    params.len(),
                )?;
                let receiver = ir.add_expr(IrExpr::GetValue(0));
                let bridge_arguments = (0..params.len())
                    .map(|parameter| {
                        ir.add_expr(IrExpr::GetValue(
                            u32::try_from(parameter + 1).expect("too many super parameters"),
                        ))
                    })
                    .collect::<Vec<_>>();
                let invocation = match realization {
                    krusty::libraries::MemberRealization::Dispatch => ir.add_expr(IrExpr::Call {
                        callee: Box::new(Callee::Special {
                            owner,
                            name,
                            descriptor,
                            interface,
                            source_member,
                            source,
                        }),
                        dispatch_receiver: Some(receiver),
                        args: bridge_arguments,
                    }),
                    // As for a direct `super` call below, the receiver stays the dispatch receiver,
                    // so a receiver-first holder static loads it at its own class.
                    krusty::libraries::MemberRealization::Direct { pass_receiver } => {
                        ir.add_expr(IrExpr::Call {
                            callee: Box::new(Callee::Static {
                                owner,
                                name,
                                descriptor,
                                inline: krusty::libraries::InlineKind::None,
                            }),
                            dispatch_receiver: pass_receiver.then_some(receiver),
                            args: bridge_arguments,
                        })
                    }
                    krusty::libraries::MemberRealization::Intrinsic(_)
                    | krusty::libraries::MemberRealization::RangeConstruction { .. } => {
                        return Err(source.map_or(
                            ModuleRealizationTarget::Classifier(owner),
                            ModuleRealizationTarget::Callable,
                        ));
                    }
                };
                // An accessor to a suspend member suspends with it: it takes the caller's
                // continuation, hands it to the member and returns the member's answer as it is.
                // Its signature is the declaration's, whatever this call substitutes into it.
                let suspends = ir.suspend_calls.contains_key(&(raw as ExprId));
                if decl_line != 0 && !suspends {
                    ir.mark_dispatch_line(invocation, decl_line);
                }
                if let Some(result) = boxed_result {
                    property_realizations.record_boxed_super_call(invocation, result);
                }
                if let Some(access) = accessed_property {
                    ir.module_member_accesses.insert(invocation, access);
                }
                // The bridge forwards its own parameters, which are the declaration's.
                ir.call_declared_params
                    .insert(invocation, params.clone().into_boxed_slice());
                let body = if ret == krusty::types::Ty::Unit && !suspends {
                    let returned = ir.add_expr(IrExpr::Return(None));
                    ir.add_expr(IrExpr::Block {
                        stmts: vec![invocation, returned],
                        value: None,
                    })
                } else {
                    let returned = ir.add_expr(IrExpr::Return(Some(invocation)));
                    // kotlinc's suspend accessor starts its line with the accessor itself.
                    if decl_line != 0 && suspends {
                        ir.set_statement_line(returned, decl_line);
                    }
                    ir.add_expr(IrExpr::Block {
                        stmts: vec![returned],
                        value: None,
                    })
                };
                let mut bridge_params = Vec::with_capacity(params.len() + 1);
                bridge_params.push(krusty::types::Ty::obj_name(dispatch_owner));
                bridge_params.extend(params);
                let function = ir.add_fun(IrFunction {
                    // Temporary JVM name until the recorded invocation has its final mapped name.
                    name: format!("access$pending${}", ir.functions.len()),
                    params: bridge_params,
                    ret,
                    body: Some(body),
                    is_static: true,
                    dispatch_receiver: None,
                    param_checks: Vec::new(),
                });
                ir.classes[class].methods.push(function);
                ir.synthetic_methods.insert(function);
                if suspends {
                    ir.suspend_funs.push(function);
                    ir.suspend_calls.insert(invocation, ret);
                }
                ir.publish_generated_debug_member(
                    dispatch_owner,
                    krusty::ir::IrGeneratedFunctionPublication {
                        function,
                        parameter_identities,
                        metadata: None,
                        debug: krusty::ir::IrGeneratedDeclarationDebug::LocalsOnly,
                    },
                );
                accessors.record(selected, function, invocation);
                function
            };
            // The call now passes the enclosing receiver ahead of the declaration's arguments, so
            // its declared parameters are the accessor's.
            let mut declared = ir
                .call_declared_params
                .remove(&(raw as ExprId))
                .map(Vec::from)
                .unwrap_or_default();
            declared.insert(0, krusty::types::Ty::obj_name(dispatch_owner));
            ir.call_declared_params
                .insert(raw as ExprId, declared.into_boxed_slice());
            let mut bridge_call_arguments = Vec::with_capacity(args.len() + 1);
            bridge_call_arguments.push(
                dispatch_receiver.ok_or(ModuleRealizationTarget::Classifier(dispatch_owner))?,
            );
            bridge_call_arguments.extend(args);
            ir.exprs[raw] = IrExpr::Call {
                callee: Box::new(Callee::ClassStatic {
                    owner: dispatch_owner,
                    function,
                }),
                dispatch_receiver: None,
                args: bridge_call_arguments,
            };
        } else {
            if let Some(result) = boxed_result {
                property_realizations.record_boxed_super_call(raw as ExprId, result);
            }
            if let Some(access) = accessed_property {
                ir.module_member_accesses.insert(raw as ExprId, access);
            }
            // The `invokespecial` leaves what its descriptor returns, the reference slot that a
            // checked result is asserted at before it is unboxed.
            let left = krusty::jvm::physical_type::method_return_operand_ty(&descriptor)
                .filter(|left| left.is_reference());
            if let Some(left) = left {
                ir.set_physical_type(raw as ExprId, left);
            }
            ir.exprs[raw] = match realization {
                krusty::libraries::MemberRealization::Dispatch => IrExpr::Call {
                    callee: Box::new(Callee::Special {
                        owner,
                        name,
                        descriptor,
                        interface,
                        source_member,
                        source,
                    }),
                    dispatch_receiver,
                    args,
                },
                // The receiver stays the call's dispatch receiver: a receiver-first holder
                // static loads it at its own class, as the original dispatch did.
                krusty::libraries::MemberRealization::Direct { pass_receiver } => IrExpr::Call {
                    callee: Box::new(Callee::Static {
                        owner,
                        name,
                        descriptor,
                        inline: krusty::libraries::InlineKind::None,
                    }),
                    dispatch_receiver: if pass_receiver {
                        Some(
                            dispatch_receiver
                                .ok_or(ModuleRealizationTarget::Classifier(dispatch_owner))?,
                        )
                    } else {
                        None
                    },
                    args,
                },
                krusty::libraries::MemberRealization::Intrinsic(_)
                | krusty::libraries::MemberRealization::RangeConstruction { .. } => {
                    return Err(source.map_or(
                        ModuleRealizationTarget::Classifier(owner),
                        ModuleRealizationTarget::Callable,
                    ));
                }
            };
        }
        continue;
    }
    Ok(())
}

/// Map backend-neutral stable module call targets to JVM file facades. Candidate selection and
/// argument mapping are already complete; this pass performs only the JVM container/name
/// realization and therefore never reads imports, scopes, or overload sets.
pub(super) fn realize(
    ir: &mut IrFile,
    file_classes: &FileClasses,
    classifiers: &dyn krusty::backend::BackendClassifierSource,
    callables: &krusty::backend::CheckedBackendCallables,
    property_realizations: &mut PropertyRealizations,
    super_accessors: &mut SuperAccessors,
    jvm_default: crate::ir_emit::JvmDefaultMode,
) -> Result<(), ModuleRealizationTarget> {
    let facades = &file_classes.containers[..];
    realize_declared_function_names(ir)?;
    realize_default_accessor_names(ir)?;
    realize_super_calls(
        ir,
        classifiers,
        callables,
        property_realizations,
        super_accessors,
        jvm_default,
    )?;
    prepare_inherited_default_calls(ir)?;
    for raw in 0..ir.exprs.len() {
        // A property accessor call keeps its declaration's parameter vector (contexts, receiver,
        // value), the same checked fact an ordinary call carries for representation boundaries.
        let mut accessor_parameters = None;
        let mut private_accessor_call = None;
        let mut annotation_member_semantic = None::<(PropertyId, krusty::types::Ty)>;
        let mut declared_getter_result = None::<krusty::types::Ty>;
        let replacement = match ir.exprs[raw].clone() {
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::Module {
                target,
                name,
                params,
                ret,
            } = &**call_callee =>
            {
                let failure = ModuleRealizationTarget::Callable(*target);
                let callable = ir
                    .referenced_module_callables
                    .get(target)
                    .cloned()
                    .ok_or(failure)?;
                if callable.flags.has(krusty::fir::DeclarationFlags::INLINE) {
                    ir.module_inline_calls.insert(raw as ExprId);
                }
                let physical_name = header_jvm_name(&callable.annotations)
                    .map_err(|()| failure)?
                    .unwrap_or(name)
                    .to_owned();
                if callable.owner.is_some() {
                    return Err(failure);
                }
                let owner =
                    call_owner(callable.placement, callable.source, file_classes).ok_or(failure)?;
                Some(IrExpr::Call {
                    callee: Box::new(Callee::CrossFile {
                        facade: owner,
                        name: physical_name,
                        params: params.to_vec(),
                        ret: *ret,
                        module_target: Some(*target),
                        module_default_call: false,
                    }),
                    dispatch_receiver,
                    args,
                })
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyRead {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    substitutions: _,
                } = &**checked_op =>
            {
                let property = ir
                    .referenced_module_properties
                    .get(target)
                    .cloned()
                    .ok_or(ModuleRealizationTarget::Property(*target))?;
                let mut selected_parameters = property.context_parameters.clone();
                if let Some(receiver) = property.extension_receiver {
                    selected_parameters.push(receiver);
                }
                ir.module_member_accesses.insert(
                    raw as ExprId,
                    krusty::ir::IrModuleMemberAccess::Property {
                        target: *target,
                        write: false,
                        selected_parameters: selected_parameters.into_boxed_slice(),
                    },
                );
                if let Some(access) = jvm_field_access(&property, facades) {
                    property_realizations.record_physical(raw as ExprId, access);
                    Some(IrExpr::PropertyRead {
                        receiver: *dispatch_receiver,
                        owner: property.owner.unwrap_or(TypeName::ROOT),
                        name: property.name.clone(),
                        ty: property.ty,
                        interface: owner_is_jvm_interface(&property),
                        operation: Some(raw as ExprId),
                        declaration: None,
                    })
                } else {
                    let RealizedAccessor {
                        call,
                        parameters,
                        semantic,
                        private_accessor,
                    } = realize_property(
                        &property,
                        file_classes,
                        *target,
                        *dispatch_receiver,
                        *extension_receiver,
                        context_arguments.clone(),
                        None,
                    )?;
                    accessor_parameters = Some(parameters);
                    private_accessor_call = private_accessor;
                    annotation_member_semantic = semantic.map(|ty| (*target, ty));
                    // The getter returns the property's declared type: a property declared as a
                    // value class hands back its carrier, never a box.
                    declared_getter_result = semantic.is_none().then_some(property.ty);
                    Some(call)
                }
            }
            IrExpr::Checked(ref checked_op)
                if let IrCheckedOperation::PropertyWrite {
                    target,
                    dispatch_receiver,
                    extension_receiver,
                    context_arguments,
                    value,
                    substitutions: _,
                } = &**checked_op =>
            {
                let property = ir
                    .referenced_module_properties
                    .get(target)
                    .cloned()
                    .ok_or(ModuleRealizationTarget::Property(*target))?;
                let mut selected_parameters = property.context_parameters.clone();
                if let Some(receiver) = property.extension_receiver {
                    selected_parameters.push(receiver);
                }
                selected_parameters.push(property.ty);
                ir.module_member_accesses.insert(
                    raw as ExprId,
                    krusty::ir::IrModuleMemberAccess::Property {
                        target: *target,
                        write: true,
                        selected_parameters: selected_parameters.into_boxed_slice(),
                    },
                );
                if let Some(access) = jvm_field_access(&property, facades) {
                    if !property.mutable {
                        return Err(ModuleRealizationTarget::Property(*target));
                    }
                    property_realizations.record_physical(raw as ExprId, access);
                    Some(IrExpr::PropertyWrite {
                        receiver: *dispatch_receiver,
                        owner: property.owner.unwrap_or(TypeName::ROOT),
                        name: property.name.clone(),
                        value: *value,
                        ty: property.ty,
                        interface: owner_is_jvm_interface(&property),
                        operation: Some(raw as ExprId),
                    })
                } else {
                    let RealizedAccessor {
                        call,
                        parameters,
                        private_accessor,
                        ..
                    } = realize_property(
                        &property,
                        file_classes,
                        *target,
                        *dispatch_receiver,
                        *extension_receiver,
                        context_arguments.clone(),
                        Some(*value),
                    )?;
                    accessor_parameters = Some(parameters);
                    private_accessor_call = private_accessor;
                    Some(call)
                }
            }
            IrExpr::Call {
                callee: ref call_callee,
                dispatch_receiver,
                args,
            } if let Callee::Virtual {
                owner,
                name,
                descriptor,
                params,
                interface,
                module_target: Some(target),
                target: virtual_target,
            } = &**call_callee =>
            {
                let failure = ModuleRealizationTarget::Callable(*target);
                let callable = ir.referenced_module_callables.get(target).ok_or(failure)?;
                header_jvm_name(&callable.annotations)
                    .map_err(|()| failure)?
                    .filter(|physical| *physical != name)
                    .map(|physical| IrExpr::Call {
                        callee: Box::new(Callee::Virtual {
                            owner: *owner,
                            name: physical.to_owned(),
                            descriptor: descriptor.to_string(),
                            params: params.clone(),
                            interface: *interface,
                            module_target: Some(*target),
                            target: virtual_target.clone(),
                        }),
                        dispatch_receiver,
                        args,
                    })
            }
            IrExpr::SingletonValue { classifier } => {
                let failure = ModuleRealizationTarget::Classifier(classifier);
                let (owner, field) =
                    super::singleton_storage::of(classifiers, classifier).ok_or(failure)?;
                Some(IrExpr::ExternalStaticInstance {
                    owner,
                    ty: classifier,
                    field,
                })
            }
            _ => None,
        };
        if let Some(replacement) = replacement {
            ir.exprs[raw] = replacement;
        }
        if let Some(parameters) = accessor_parameters {
            ir.call_declared_params
                .insert(raw as ExprId, parameters.into_boxed_slice());
        }
        if let Some(accessor) = private_accessor_call {
            ir.private_property_accessor_calls
                .insert(raw as ExprId, accessor);
        }
        if let Some(declared) = declared_getter_result {
            ir.call_declared_ret.insert(raw as ExprId, declared);
        }
        if let Some((target, semantic)) = annotation_member_semantic {
            let IrExpr::Call {
                callee: call_callee,
                ..
            } = &ir.exprs[raw]
            else {
                return Err(ModuleRealizationTarget::Property(target));
            };
            let Callee::Virtual {
                params: Some((_, physical)),
                ..
            } = &**call_callee
            else {
                return Err(ModuleRealizationTarget::Property(target));
            };
            let physical = *physical;
            if physical != semantic {
                let call =
                    super::external_calls::bridge_external_result(ir, raw, physical, semantic);
                ir.call_declared_ret.insert(call, physical);
            }
        }
    }
    Ok(())
}

/// Bind an inherited default call to its exact provider before value-class lowering changes any
/// physical carrier. Module providers retain the backend-neutral default-call node for the later
/// mask pass, but its declaration signature becomes the provider's; an external provider enters
/// the ordinary dependency realization path with the selected module result kept as its semantic
/// result. Neither path performs lookup or overload selection.
fn prepare_inherited_default_calls(ir: &mut IrFile) -> Result<(), ModuleRealizationTarget> {
    let expression_count = ir.exprs.len();
    for raw in 0..expression_count {
        let expression = raw as ExprId;
        let IrExpr::Call {
            callee: call_callee,
            dispatch_receiver,
            args,
        } = ir.exprs[raw].clone()
        else {
            continue;
        };
        let Callee::ModuleWithDefaults {
            target,
            default_provider,
            name,
            params,
            ret,
            defaults,
            dispatch_receiver_ty,
            extension_receiver_parameter,
        } = *call_callee
        else {
            continue;
        };
        match default_provider {
            krusty::fir::ResolvedFunctionOverrideTarget::Module(provider) => {
                if provider == target {
                    continue;
                }
                let provider_header = ir
                    .referenced_module_callables
                    .get(&provider)
                    .cloned()
                    .ok_or(ModuleRealizationTarget::Callable(provider))?;
                let provider_params = provider_header.parameters.into_vec();
                let provider_ret = provider_header.result;
                ir.exprs[raw] = IrExpr::Call {
                    callee: Box::new(Callee::ModuleWithDefaults {
                        target,
                        default_provider,
                        name,
                        params: provider_params.clone(),
                        ret: provider_ret,
                        defaults,
                        dispatch_receiver_ty: provider_header
                            .owner
                            .map(krusty::types::Ty::obj_name),
                        extension_receiver_parameter,
                    }),
                    dispatch_receiver,
                    args,
                };
                ir.call_declared_params
                    .insert(expression, provider_params.into_boxed_slice());
                let call =
                    super::external_calls::bridge_external_result(ir, raw, provider_ret, ret);
                ir.call_declared_ret.insert(call, provider_ret);
            }
            krusty::fir::ResolvedFunctionOverrideTarget::External(provider) => {
                ir.exprs[raw] = IrExpr::Call {
                    callee: Box::new(Callee::External {
                        delegated_forwarder: None,
                        target: provider,
                        default_provider: Some(provider),
                        params,
                        ret,
                        substitutions: Vec::new(),
                        defaults: defaults.into_vec(),
                        extension_receiver_parameter,
                        operator: None,
                    }),
                    dispatch_receiver,
                    args,
                };
                if let Some(receiver) = dispatch_receiver_ty {
                    ir.ext_call_source_receiver.insert(expression, receiver);
                }
            }
        }
    }
    Ok(())
}

/// A module property access realized as an accessor call.
struct RealizedAccessor {
    call: IrExpr,
    /// The declared parameters of the call's source arguments, in argument order. A dispatch
    /// receiver is never one of them, even when the physical accessor takes it first.
    parameters: Vec<krusty::types::Ty>,
    /// The semantic result of an annotation member read whose JVM result differs from it.
    semantic: Option<krusty::types::Ty>,
    /// Set when the call is a private member property's static accessor.
    private_accessor: Option<krusty::ir::PrivatePropertyAccessorCall>,
}

fn realize_property(
    property: &IrModuleProperty,
    file_classes: &FileClasses,
    target: PropertyId,
    dispatch_receiver: Option<krusty::ir::ExprId>,
    extension_receiver: Option<krusty::ir::ExprId>,
    context_arguments: Vec<krusty::ir::ExprId>,
    value: Option<krusty::ir::ExprId>,
) -> Result<RealizedAccessor, ModuleRealizationTarget> {
    let failure = ModuleRealizationTarget::Property(target);
    if context_arguments.len() != property.context_parameters.len() {
        return Err(failure);
    }
    let companion_associated = property.companion_associated;
    let ty = property.ty;
    let mutable = property.mutable;
    if value.is_some() && !mutable {
        return Err(failure);
    }
    let mut parameters = property.context_parameters.clone();
    let mut arguments = context_arguments;
    if let Some(receiver_ty) = (!companion_associated)
        .then_some(property.extension_receiver)
        .flatten()
    {
        parameters.push(receiver_ty);
        arguments.push(extension_receiver.ok_or(failure)?);
    } else if extension_receiver.is_some() {
        return Err(failure);
    }
    if let Some(value) = value {
        parameters.push(ty);
        arguments.push(value);
    }
    let stored = if property.owner_kind == Some(IrClassifierKind::Annotation) {
        crate::annotation_kclass::annotation_member_jvm_type(ty)
    } else {
        ty
    };
    let ret = if value.is_some() {
        krusty::types::Ty::Unit
    } else {
        stored
    };
    let semantic = (value.is_none() && stored != ty).then_some(ty);
    let setter = value.is_some();
    let accessor = module_property_accessor_name(property, setter).map_err(|()| failure)?;
    let private = private_property_accessor(property, setter, &accessor);
    if let Some(classifier) = property.owner {
        if property.owner_kind.is_none() {
            return Err(failure);
        }
        if let Some(private) =
            private.filter(|_| property.owner_kind == Some(IrClassifierKind::Class))
        {
            // The owner's static accessor takes the instance first. The instance stays the call's
            // dispatch receiver, so the declared parameters remain those of the source arguments;
            // only the descriptor carries the receiver slot.
            let mut physical = vec![krusty::types::Ty::obj_name(classifier)];
            physical.extend(parameters.iter().copied());
            let private_accessor =
                private_accessor_call(property, setter, &private, accessor, failure)?;
            return Ok(RealizedAccessor {
                call: IrExpr::Call {
                    callee: Box::new(Callee::Static {
                        owner: classifier,
                        name: private.name,
                        descriptor: krusty::jvm::method_descriptors::ir_method_desc(
                            &physical, &ret,
                        ),
                        inline: krusty::libraries::InlineKind::None,
                    }),
                    dispatch_receiver: Some(dispatch_receiver.ok_or(failure)?),
                    args: arguments,
                },
                parameters,
                semantic,
                private_accessor: Some(private_accessor),
            });
        }
        Ok(RealizedAccessor {
            call: IrExpr::Call {
                callee: Box::new(Callee::Virtual {
                    owner: classifier,
                    name: accessor,
                    descriptor: String::new(),
                    params: Some((parameters.clone(), ret)),
                    interface: owner_is_jvm_interface(property),
                    module_target: None,
                    target: Some(if value.is_some() {
                        krusty::ir::IrVirtualTarget::PropertySetter(
                            krusty::fir::ResolvedPropertyOverrideTarget::Module(target),
                        )
                    } else {
                        krusty::ir::IrVirtualTarget::PropertyGetter(
                            krusty::fir::ResolvedPropertyOverrideTarget::Module(target),
                        )
                    }),
                }),
                dispatch_receiver: Some(dispatch_receiver.ok_or(failure)?),
                args: arguments,
            },
            parameters,
            semantic,
            private_accessor: None,
        })
    } else {
        if dispatch_receiver.is_some() {
            return Err(failure);
        }
        // A private property's synthetic accessor is the part's own; its declared accessors are
        // invoked through the facade.
        let (facade, name, private_accessor) = match private {
            Some(private) => {
                let call = private_accessor_call(property, setter, &private, accessor, failure)?;
                let part = static_owner(
                    property.placement,
                    property.source,
                    &file_classes.containers,
                )
                .ok_or(failure)?;
                (part, private.name, Some(call))
            }
            None => (
                call_owner(property.placement, property.source, file_classes).ok_or(failure)?,
                accessor,
                None,
            ),
        };
        Ok(RealizedAccessor {
            call: IrExpr::Call {
                callee: Box::new(Callee::CrossFile {
                    facade,
                    name,
                    params: parameters.clone(),
                    ret,
                    module_target: None,
                    module_default_call: false,
                }),
                dispatch_receiver: None,
                args: arguments,
            },
            parameters,
            semantic: None,
            private_accessor,
        })
    }
}

/// The synthetic accessor through which code of another class reaches a PRIVATE module property.
/// Only a non-private inline body of the declaring file names one, and its copy runs in the
/// caller's class, as kotlinc's does: a field-backed accessor is `access$get<X>$p`
/// (`access$set<X>$p`); one the source declares, or a delegate supplies, is `access$get<X>`
/// (`access$set<X>`), which calls it. A `const val` is read as its value and has none.
fn private_property_accessor(
    property: &IrModuleProperty,
    setter: bool,
    accessor: &str,
) -> Option<PrivateAccessor> {
    use krusty::fir::DeclarationFlags;
    let visibility = if setter {
        property.setter_visibility
    } else {
        property.visibility
    };
    if !visibility.is_private() || property.flags.has(DeclarationFlags::CONST) {
        return None;
    }
    let declared = property.flags.has(DeclarationFlags::DELEGATED)
        || property.flags.has(if setter {
            DeclarationFlags::CUSTOM_SETTER
        } else {
            DeclarationFlags::CUSTOM_GETTER
        });
    Some(PrivateAccessor {
        name: crate::private_static_access::member_property_accessor_name(accessor, declared),
        calls_declared_accessor: declared,
    })
}

/// The synthetic accessor of a private module property, and whether it calls a declared accessor
/// rather than touching the backing field.
struct PrivateAccessor {
    name: String,
    calls_declared_accessor: bool,
}

/// The facts the value-class pass realizes a private accessor call's JVM name from. A field
/// accessor (`access$get<X>$p`) keeps its plain name, as kotlinc's does; one that calls a declared
/// accessor embeds that accessor's mangled name unless `@JvmName` writes it.
fn private_accessor_call(
    property: &IrModuleProperty,
    setter: bool,
    private: &PrivateAccessor,
    accessor: String,
    failure: ModuleRealizationTarget,
) -> Result<krusty::ir::PrivatePropertyAccessorCall, ModuleRealizationTarget> {
    let written = module_property_written_accessor_name(property, setter).map_err(|()| failure)?;
    Ok(krusty::ir::PrivatePropertyAccessorCall {
        mangled_accessor: (private.calls_declared_accessor && written.is_none())
            .then_some(accessor),
        result: if setter {
            krusty::types::Ty::Unit
        } else {
            property.ty
        },
    })
}

/// Resolve each foreign inline template's declaring source unit to its JVM file facade.
pub(super) fn resolve_foreign_template_facades(ir: &mut IrFile, facades: &[FacadeClass]) {
    let templates = ir
        .foreign_template_sources()
        .filter_map(|(function, source)| Some((function, facade_for(source, facades)?)))
        .collect::<Vec<_>>();
    ir.record_foreign_template_facades(templates);
}

/// The class realizing a module declaration with no dispatch owner: its file facade, or the
/// declaring class of a `companion { … }` block member.
pub(super) fn static_owner(
    placement: IrStaticPlacement,
    source: IrModuleSource,
    facades: &[FacadeClass],
) -> Option<krusty::types::TypeName> {
    match placement {
        IrStaticPlacement::Package => facade_for(source, facades),
        IrStaticPlacement::CompanionBlock { declaring_class } => Some(declaring_class),
    }
}

/// The class a call to a static declaration of `source` names: a multifile part's members are
/// invoked through the part's public facade, everything else through its declaring class.
pub(super) fn call_owner(
    placement: IrStaticPlacement,
    source: IrModuleSource,
    file_classes: &FileClasses,
) -> Option<krusty::types::TypeName> {
    let class = file_classes.containers.get(source.source.raw() as usize)?;
    match (placement, class.multifile_type_name(source.package)) {
        (IrStaticPlacement::Package, Some(facade)) => Some(facade),
        _ => static_owner(placement, source, &file_classes.containers),
    }
}

/// The facade class of `source`, from each source's facade class.
pub(super) fn facade_for(
    source: IrModuleSource,
    facades: &[FacadeClass],
) -> Option<krusty::types::TypeName> {
    Some(
        facades
            .get(source.source.raw() as usize)?
            .type_name(source.package),
    )
}
