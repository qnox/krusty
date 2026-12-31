//! What a `super` access enters: the method of a `super` call, and the accessor or storage of a
//! `super` property access. Neither dispatches.

use krusty::backend::class_tables::module_slots::PlannedMember;
use krusty::fir::ResolvedPropertyOverrideTarget::{External, Module};
use krusty::ir::IrSuperForwarder;

use super::*;

/// A `kotlin.Any` member of a base the runtime owns, as a `super` call reaches it.
#[derive(Clone, Copy)]
struct RuntimeBaseMember {
    member: AnyMember,
    /// The base is a runtime exception class, whose `toString` is `kotlin.Throwable`'s.
    throwable: bool,
}

impl Body<'_> {
    /// A `super` call or property access.
    pub(super) fn super_call(
        &mut self,
        callee: &Callee,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let Callee::Super {
            owner,
            kind,
            declaration,
            forwarder,
            params,
            ret,
            ..
        } = callee
        else {
            return Err("a `super` access through another calling convention".to_string());
        };
        // A member a class supplies by delegation is the method that class generates for it.
        let owner = match forwarder.as_deref() {
            Some(IrSuperForwarder {
                function: Some(method),
                ..
            }) => return self.super_method(*method, *ret, receiver, args),
            Some(forwarder) => &forwarder.class,
            None => owner,
        };
        if let (Some(ResolvedFunctionOverrideTarget::External(target)), None) =
            (declaration, forwarder)
        {
            return match self.ir.dependency_methods.get(target) {
                // The dependency member is a method of a class this file materializes.
                Some(&function) => self.direct_member_call(function, receiver, args),
                None => match self.runtime_base_member(*owner, *target) {
                    Some(member) => self.runtime_base_super_call(member, receiver, args, *ret),
                    None => self.dependency_super_call(*target, params.len(), *ret, receiver, args),
                },
            };
        }
        if self.ir.class_id_by_name(*owner).is_none() {
            if let Some(member) = self.plan.super_member(*owner, *kind, *declaration)? {
                return self.laid_out_super_access((*owner, member), callee, receiver, args);
            }
        }
        match (*kind, declaration) {
            (IrSuperCallKind::Function, Some(ResolvedFunctionOverrideTarget::Module(callable))) => {
                match self.ir.checked_callable_functions.get(callable) {
                    Some(&function) => {
                        let function = self.super_target(callee, function)?;
                        self.super_method(function, *ret, receiver, args)
                    }
                    None => self.laid_out_super_call(*callable, (params, *ret), receiver, args),
                }
            }
            (IrSuperCallKind::PropertyGetter(Module(property)), _) => {
                self.super_property((*owner, *ret), property, false, receiver, args)
            }
            (IrSuperCallKind::PropertySetter(Module(property)), _) => {
                self.super_property((*owner, *ret), property, true, receiver, args)
            }
            (
                IrSuperCallKind::PropertyGetter(External(_))
                | IrSuperCallKind::PropertySetter(External(_)),
                _,
            ) => Err("a `super` access to a dependency's property no class delegates".to_string()),
            (IrSuperCallKind::Function, _) => {
                Err("a `super` call without its selected declaration".to_string())
            }
        }
    }

    /// A `super` access to `member` of the class it names, which an earlier file laid out.
    fn laid_out_super_access(
        &mut self,
        (owner, member): (TypeName, PlannedMember<'_>),
        callee: &Callee,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let Callee::Super {
            kind,
            declaration,
            params,
            ret,
            ..
        } = callee
        else {
            return Err("a `super` access through another calling convention".to_string());
        };
        match (member, *kind) {
            (
                PlannedMember::Slot {
                    slot,
                    parameters,
                    result,
                },
                _,
            ) => {
                let function = self
                    .laid_out_classes
                    .get(owner)
                    .and_then(|class| class.entries.get(slot as usize).copied().flatten())
                    .ok_or("a `super` access to a slot its class's record does not hold")?;
                if parameters.len() != args.len() {
                    return Err("a `super` access whose arguments do not match its member".into());
                }
                self.value(receiver, Ty::obj_name(owner))?;
                for (&arg, &parameter) in args.iter().zip(parameters) {
                    self.argument(arg, parameter)?;
                }
                self.code.call(function);
                if result == *ret {
                    return Ok(());
                }
                self.coerce_emitted_value(result, *ret)
            }
            (PlannedMember::Final, IrSuperCallKind::Function) => match declaration {
                Some(ResolvedFunctionOverrideTarget::Module(callable)) => {
                    self.laid_out_super_call(*callable, (params, *ret), receiver, args)
                }
                _ => Err("a `super` call without its selected declaration".to_string()),
            },
            (PlannedMember::Final, IrSuperCallKind::PropertyGetter(Module(property))) => {
                self.property_read(None, property, Some(receiver))?;
                let declared = self
                    .ir
                    .referenced_module_properties
                    .get(&property)
                    .ok_or("a `super` read of a property with no module record")?
                    .ty;
                if declared == *ret {
                    return Ok(());
                }
                self.coerce_emitted_value(declared, *ret)
            }
            (PlannedMember::Final, IrSuperCallKind::PropertySetter(Module(property))) => {
                let &[value] = args else {
                    return Err("a `super` write of a property with other operands".to_string());
                };
                self.property_write(None, property, Some(receiver), value)
            }
            (
                PlannedMember::Final,
                IrSuperCallKind::PropertyGetter(External(_))
                | IrSuperCallKind::PropertySetter(External(_)),
            ) => Err("a `super` access to a dependency's property its class does not hold".into()),
        }
    }

    /// `super.p` and `super.p = v`: the selected declaration's own realization of the property, the
    /// nearest one above the access. Nothing here dispatches, since the override that asks is what
    /// the slot reaches: a source accessor of that declaration runs directly, and a default one is
    /// the field its class contributes.
    pub(super) fn super_property(
        &mut self,
        (owner, result): (TypeName, Ty),
        target: PropertyId,
        setter: bool,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let (class, index) = self.member_property(None, target)?;
        // An interface's property the named class implements by delegation: the access enters
        // the accessor that class runs for it.
        if let Some(named) =
            krusty::backend::class_tables::delegating_super_class(self.ir, owner, class)
        {
            let role = if setter {
                AccessorRole::Setter
            } else {
                AccessorRole::Getter
            };
            let key = role.key(ResolvedPropertyOverrideTarget::Module(target));
            if let Some(method) = self.file_classes()?.tables.table(named).method(&key)? {
                return self.super_method(method, result, receiver, args);
            }
        }
        let property = self.ir.classes[class as usize].properties[index].clone();
        let missing = || {
            format!(
                "a `super` access to `{}` with neither an accessor nor storage",
                property.name
            )
        };
        match (setter, args) {
            (false, []) => match (property.getter, property.backing_field) {
                (Some(getter), _) => self.direct_member_call(getter, receiver, &[]),
                (None, Some(field)) => {
                    self.guarded_field_read(receiver, class, field)?;
                    let raw = property
                        .storage_ty
                        .unwrap_or(self.ir.classes[class as usize].fields[field as usize].ty);
                    let stored = if raw == Ty::Unit {
                        Ty::nullable(Ty::Unit)
                    } else {
                        raw
                    };
                    if stored != property.ty {
                        self.coerce_emitted_value(stored, property.ty)?;
                    }
                    Ok(())
                }
                (None, None) => Err(missing()),
            },
            (true, [value]) => match (property.setter, property.backing_field) {
                (Some(setter), _) => self.direct_member_call(setter, receiver, &[*value]),
                (None, Some(field)) => self.field_write(receiver, class, field, *value),
                (None, None) => Err(missing()),
            },
            _ => Err(format!(
                "a `super` access to `{}` with {} operands",
                property.name,
                args.len()
            )),
        }
    }

    /// Calls the method a `super` access enters, answering at `result`, the carrier of the
    /// declaration the access selected. The method may carry its result another way: a delegating
    /// class of `Channel<Int>` answers the `Int` where `Channel<E>` answers a box.
    pub(super) fn super_method(
        &mut self,
        method: FunId,
        result: Ty,
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        self.direct_member_call(method, receiver, args)?;
        let answered = self.ir.functions[method as usize].ret;
        if answered == result {
            return Ok(());
        }
        self.coerce_emitted_value(answered, result)
    }

    /// The method a `super` call that selected `function` enters. A class the call names may
    /// implement the selected interface member by delegation: the call enters the method that
    /// class runs for it, not the interface's own body.
    pub(super) fn super_target(
        &self,
        callee: &Callee,
        function: FunId,
    ) -> Result<FunId, Unsupported> {
        let declaration = &self.ir.functions[function as usize];
        let Callee::Super { owner, .. } = callee else {
            return Ok(function);
        };
        let Some(declaring) = declaration
            .dispatch_receiver
            .and_then(|receiver| self.ir.class_id_by_name(receiver))
        else {
            return Ok(function);
        };
        let Some(class) =
            krusty::backend::class_tables::delegating_super_class(self.ir, *owner, declaring)
        else {
            return Ok(function);
        };
        let key = function_key(self.ir, declaring, function);
        let method = self.file_classes()?.tables.table(class).method(&key)?;
        Ok(method.unwrap_or(function))
    }

    /// `super.f(args)` for a method of a superclass an earlier file laid out, called directly. The
    /// call's parameter and result types are carried as that file's function takes and answers.
    fn laid_out_super_call(
        &mut self,
        callable: CallableId,
        (params, ret): (&[Ty], Ty),
        receiver: u32,
        args: &[u32],
    ) -> Result<(), Unsupported> {
        let (function, ty) = self
            .file_classes()?
            .laid_out_method(callable)
            .ok_or("a `super` call to a member of another file")?;
        let (carried, results) = self
            .module
            .func_signature(ty)
            .ok_or("a `super` call to a function of no function type")?;
        let mut expected = vec![REFERENCE];
        for param in params {
            expected.push(super::super::parameter_carrier_of(*param)?);
        }
        if params.len() != args.len()
            || carried != expected
            || results != carrier(ret)?.into_iter().collect::<Vec<_>>()
        {
            return Err(
                "a `super` call to a member of another file carried differently".to_string(),
            );
        }
        self.value(receiver, any())?;
        for (&arg, param) in args.iter().zip(params) {
            self.argument(arg, *param)?;
        }
        self.code.call(function);
        Ok(())
    }

    /// The `kotlin.Any` member a `super` call to `target` reaches through `owner`, when the runtime
    /// owns the members of the base declaring `target`: `kotlin.Any` itself, or a runtime exception
    /// class, whose `toString` is `kotlin.Throwable`'s.
    fn runtime_base_member(
        &self,
        owner: TypeName,
        target: krusty::fir::ExternalCallableId,
    ) -> Option<RuntimeBaseMember> {
        // The call runs the declaration it selected, which `owner` may inherit from such a base
        // through classes that do not override it.
        let declaration = self.callables.callable(target)?;
        let implementer = match declaration.declaration_owner {
            Some(krusty::types::SemanticCallableOwner::Classifier(implementer)) => implementer,
            _ => owner,
        };
        let throwable = if implementer == krusty::types::wk::any() {
            false
        } else if super::super::super::classes::is_runtime_exception(self.classifiers, implementer)
        {
            true
        } else {
            return None;
        };
        let member = krusty::backend::class_tables::any_member_of_declaration(declaration)?;
        Some(RuntimeBaseMember { member, throwable })
    }

    /// `super.equals(other)`, `super.hashCode()` or `super.toString()` to a base the runtime owns:
    /// that base's own body, which the runtime defines.
    fn runtime_base_super_call(
        &mut self,
        RuntimeBaseMember { member, throwable }: RuntimeBaseMember,
        receiver: u32,
        args: &[u32],
        ret: Ty,
    ) -> Result<(), Unsupported> {
        let any = Ty::obj_name(krusty::types::wk::any());
        self.value(receiver, any)?;
        let (function, result) = match (member, args) {
            (AnyMember::Equals, [other]) => {
                self.value(*other, Ty::nullable(any))?;
                (self.runtime.objects.identity_equals, Ty::Boolean)
            }
            (AnyMember::HashCode, []) => (self.runtime.identity.hash_code, Ty::Int),
            (AnyMember::ToString, []) => (
                self.runtime.base_to_string(self.module, throwable),
                Ty::String,
            ),
            _ => {
                return Err("a `super` call to a `kotlin.Any` member with other operands".into());
            }
        };
        self.code.call(function);
        self.coerce_emitted_value(result, ret)
    }
}
