//! The JVM default bridge a versioned override forwards to. The checker has already selected
//! its provider. Emission only realizes that declaration's calling convention.

use super::super::bridge_emission::adapt_inherited_result;
use super::super::method_defaults::{default_stub_params, emit_omitted_default_placeholder};
use super::super::*;
use super::{omitted_masks, FunctionOverloads};
use crate::value_classes::{
    boxed_value_class_carrier, module_member_carrier, module_member_default_stub_name,
    provider_default_stub_value_class_box,
};
use krusty::fir::{CallableId, ResolvedFunctionOverrideTarget};
use krusty::jvm::jvm_libraries::parse_method_desc;
use krusty::jvm::method_descriptors::jvm_value_ty;

pub(super) struct DefaultStub {
    owner: String,
    name: String,
    descriptor: String,
    parameters: Vec<Ty>,
    declared_parameters: Vec<Ty>,
    result: Ty,
    declared_result: Ty,
    masks: usize,
    interface: bool,
}

impl DefaultStub {
    pub(super) fn resolve(
        overloads: &FunctionOverloads<'_>,
        provider: ResolvedFunctionOverrideTarget,
    ) -> Option<Self> {
        if !overloads.instance {
            return None;
        }
        let stub = match provider {
            ResolvedFunctionOverrideTarget::Module(callable) => Self::module(overloads, callable)?,
            ResolvedFunctionOverrideTarget::External(callable) => {
                let callable = overloads.env.dependency_callables.callable(callable)?;
                let default = callable.default_realization.as_deref()?;
                let (parameters, result) = parse_method_desc(&default.descriptor)?;
                Self {
                    owner: default.owner.render(),
                    name: default.name.clone(),
                    descriptor: default.descriptor.clone(),
                    parameters,
                    declared_parameters: callable
                        .declared_params
                        .as_deref()
                        .unwrap_or(&callable.params)
                        .to_vec(),
                    result,
                    declared_result: callable.declared_ret.unwrap_or(callable.ret),
                    masks: default.mask_count,
                    interface: callable.owner_is_interface
                        && default.owner == callable.physical_owner,
                }
            }
        };
        let suspend = overloads.ir.suspend_funs.contains(&overloads.fid);
        let extension = overloads.ir.extension_receiver_fns.contains(&overloads.fid);
        let logical = overloads
            .params
            .len()
            .checked_sub(usize::from(suspend) + usize::from(extension))?;
        (stub.masks == default_mask_count(logical)
            && stub.parameters.len() == 1 + overloads.params.len() + stub.masks + 1
            && stub.parameters[0].is_reference())
        .then_some(stub)
    }

    fn module(overloads: &FunctionOverloads<'_>, provider: CallableId) -> Option<Self> {
        let FunctionOverloads { ir, env, .. } = *overloads;
        let declaration = ir.referenced_module_callables.get(&provider)?;
        let receiver = declaration.owner?;
        let interface =
            crate::module_calls::static_owner_is_jvm_interface(ir, receiver, Some(provider));
        let holder = interface && env.jvm_default == JvmDefaultMode::Disable;
        let owner = if holder {
            format!("{}$DefaultImpls", receiver.render())
        } else {
            receiver.render()
        };
        let extension = declaration
            .parameter_identities
            .iter()
            .any(|identity| identity.role == krusty::ir::IrParameterRole::ExtensionReceiver);
        let masks = default_mask_count(declaration.parameters.len() - usize::from(extension));
        let (name, parameters, result) =
            if let Some(&function) = ir.checked_callable_functions.get(&provider) {
                let function =
                    crate::suspend_impls::default_stub_after(ir, function).unwrap_or(function);
                let physical = &ir.functions[function as usize];
                (
                    physical.name.clone(),
                    default_stub_params(ir, function, Ty::obj_name(receiver)),
                    jvm_declared_ty(&physical.ret),
                )
            } else {
                let type_parameters = declaration
                    .owner_type_parameters
                    .iter()
                    .chain(&declaration.type_parameters)
                    .cloned()
                    .collect::<Vec<_>>();
                let erased = crate::generic_erasure::erased_callable_parameters(
                    &declaration.parameters,
                    &type_parameters,
                );
                let mut parameters = vec![Ty::obj_name(receiver)];
                parameters.extend(erased.into_iter().enumerate().map(|(index, ty)| {
                    if declaration.default_parameters.contains(&index) {
                        if let Some(boxed) =
                            provider_default_stub_value_class_box(ir, declaration.parameters[index])
                        {
                            return Ty::nullable(boxed);
                        }
                        if let Some((_, boxed)) =
                        crate::default_parameter_representation::primitive_bounded_type_parameter(
                            ty,
                        )
                    {
                        return boxed;
                    }
                    }
                    jvm_value_ty(&module_member_carrier(ir, ty))
                }));
                let result = if declaration.is_suspend() {
                    parameters.push(Ty::obj("kotlin/coroutines/Continuation"));
                    Ty::obj("java/lang/Object")
                } else {
                    let erased = crate::generic_erasure::erased_callable_parameters(
                        &[declaration.result],
                        &type_parameters,
                    )[0];
                    jvm_declared_ty(&module_member_carrier(ir, erased))
                };
                parameters.extend(std::iter::repeat_n(Ty::Int, masks));
                parameters.push(Ty::obj("java/lang/Object"));
                let base_name = crate::module_calls::header_jvm_name(&declaration.annotations)
                    .ok()?
                    .unwrap_or(&declaration.name);
                let mut name = module_member_default_stub_name(ir, declaration, base_name);
                if crate::internal_names::module_callable_is_mangled(declaration) {
                    let module = crate::internal_names::sanitize_module_name(env.module_name);
                    name.push('$');
                    name.push_str(&module);
                }
                (name, parameters, result)
            };
        Some(Self {
            owner,
            name: format!("{name}$default"),
            descriptor: method_descriptor(&parameters, result),
            parameters,
            declared_parameters: declaration.parameters.to_vec(),
            result,
            declared_result: declaration.result,
            masks,
            interface: interface && !holder,
        })
    }

    pub(super) fn prepare_call(
        &self,
        overloads: &FunctionOverloads<'_>,
        kept: &[usize],
        slots: &[u16],
        cw: &mut ClassWriter,
        code: &mut CodeBuilder,
    ) -> super::DefaultStubCall {
        let FunctionOverloads {
            ir, fid, params, ..
        } = *overloads;
        let value_class_signature = ir.vc_declared_sigs.get(&fid);
        let receiver = self.parameters[0];
        code.aload(0);
        if let Some(receiver) = checkcast_internal(receiver) {
            code.checkcast(cw.class_ref(&receiver));
        }
        for (index, (&real, &stub)) in params.iter().zip(&self.parameters[1..]).enumerate() {
            if let Some(position) = kept.iter().position(|&parameter| parameter == index) {
                load(real, slots[position], code);
                let specialized = self
                    .declared_parameters
                    .get(index)
                    .zip(value_class_signature.and_then(|signature| signature.1.get(index)));
                if let Some((value_class, nullable)) =
                    specialized.and_then(|(&provider, &value)| {
                        if !provider.non_null().is_ty_param()
                            && value.kotlin_class_internal() != stub.kotlin_class_internal()
                        {
                            return None;
                        }
                        specialized_value_class(ir, provider, value, real, stub)
                    })
                {
                    emit_value_class_box_adapter(cw, code, value_class, real, nullable);
                } else if let Some(value_class) =
                    crate::default_parameter_representation::scalar_stub_value_class(ir, real, stub)
                {
                    emit_box_impl(ir, cw, &Ty::obj_name(value_class), code);
                } else if type_descriptor(real) != type_descriptor(stub) {
                    adapt_inherited_result(cw, code, real, stub);
                }
            } else {
                emit_omitted_default_placeholder(ir, cw, real, stub, code);
            }
        }
        let source_count = params.len() - usize::from(ir.suspend_funs.contains(&fid));
        let extension = usize::from(ir.extension_receiver_fns.contains(&fid));
        for mask in omitted_masks(source_count, extension, kept) {
            code.push_int(mask, cw);
        }
        code.aconst_null();
        let method = if self.interface {
            cw.interface_methodref(&self.owner, &self.name, &self.descriptor)
        } else {
            cw.methodref(&self.owner, &self.name, &self.descriptor)
        };
        let argument_words = self
            .parameters
            .iter()
            .map(|&ty| i32::from(slot_words(ty)))
            .sum();
        super::DefaultStubCall {
            method,
            argument_words,
            result: self.result,
        }
    }

    pub(super) fn adapt_result(
        &self,
        ir: &IrFile,
        fid: u32,
        result: Ty,
        cw: &mut ClassWriter,
        code: &mut CodeBuilder,
    ) {
        let value_class = if ir.suspend_funs.contains(&fid) {
            None
        } else {
            ir.vc_declared_sigs.get(&fid).and_then(|signature| {
                specialized_value_class(ir, self.declared_result, signature.2, result, self.result)
            })
        };
        if let Some((value_class, nullable)) = value_class {
            emit_value_class_unbox_adapter(cw, code, value_class, result, nullable);
        } else if type_descriptor(self.result) != type_descriptor(result) {
            adapt_inherited_result(cw, code, self.result, result);
        }
    }
}

/// A default stub can exchange the checked value-class box across a generic parameter or
/// covariant result boundary while the wrapper itself carries the underlying value.
fn specialized_value_class(
    ir: &IrFile,
    provider: Ty,
    value: Ty,
    real: Ty,
    stub: Ty,
) -> Option<(TypeName, bool)> {
    let classifier = value.kotlin_class_internal()?;
    if !stub.is_reference()
        || (provider.kotlin_class_internal() == Some(classifier)
            && stub.kotlin_class_internal() != Some(classifier))
        || real.kotlin_class_internal() == Some(classifier)
    {
        return None;
    }
    let carrier = boxed_value_class_carrier(ir, classifier)?;
    (type_descriptor(real) == type_descriptor(carrier))
        .then_some((classifier, value.is_nullable() && real.is_reference()))
}
