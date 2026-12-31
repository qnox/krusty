//! Calls that reach a member through its class: dispatch through the receiver's vtable for a
//! virtual call, and the named class's own implementation for a `super` call.

use super::objects::{any_member, ktype, CheckedProperty, TYPE_OFFSET};
use super::*;
use krusty::types::TypeName;

/// The declaration a `super` call names: its class, its member, and how the frontend selected it.
pub(super) struct SuperTarget<'c> {
    /// The call expression, whose recorded source declaration frames a suspend member.
    pub(super) site: u32,
    pub(super) owner: TypeName,
    pub(super) name: &'c str,
    pub(super) kind: krusty::ir::IrSuperCallKind,
    pub(super) declaration: Option<krusty::fir::ResolvedFunctionOverrideTarget>,
    /// The forwarder the call enters, where a class supplies the selected member by delegation.
    pub(super) forwarder: Option<&'c krusty::ir::IrSuperForwarder>,
    /// Checked call-site frame for a dependency super call, including class substitutions.
    pub(super) parameters: Option<Vec<krusty::types::Ty>>,
    pub(super) result: Option<krusty::types::Ty>,
}

/// One authenticated dependency operation that may be consumed by a published source-class slot.
pub(super) struct PublishedDependencyCall<'a> {
    pub(super) site: u32,
    pub(super) target: krusty::fir::ExternalCallableId,
    pub(super) key: krusty::backend::class_tables::module_slots::PlanKey,
    pub(super) slot_identity: krusty::fir::ExternalCallableId,
    pub(super) fact: krusty::backend::BackendCallableFact,
    pub(super) callee: Result<krusty::ir::Callee, &'static str>,
    pub(super) receiver: Option<u32>,
    pub(super) args: &'a [u32],
}

/// A function a call enters directly: what it takes after its receiver, and what it answers.
struct EnteredFunction {
    function: FuncId,
    parameters: Vec<Ty>,
    result: Ty,
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// A checked call to an overridable member of an exported source class must enter the class
    /// table. Its declaration may also have a direct linkable body, but calling that body would
    /// skip the most-derived override in the consumer module.
    pub(super) fn published_dependency_member_call(
        &mut self,
        call: PublishedDependencyCall<'_>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        use krusty::backend::class_tables::module_slots::{PlanKey, PlannedSignature};
        use krusty::types::SemanticCallableOwner;

        let PublishedDependencyCall {
            site,
            target,
            key,
            slot_identity,
            fact,
            callee,
            receiver,
            args,
        } = call;
        if matches!(
            &callee,
            Ok(krusty::ir::Callee::External { defaults, .. }) if !defaults.is_empty()
        ) {
            // The exact dependency default bridge owns this call and dispatches after evaluating
            // the declaring module's defaults.
            return None;
        }
        let receiver = receiver?;
        if !fact.is_member_function()
            || fact.owner_is_interface
            || fact.member_realization != krusty::libraries::MemberRealization::Dispatch
            || fact.compiler_intrinsic.is_some()
            || fact
                .direct_c_function
                .as_ref()
                .is_some_and(|function| function.abi() == krusty::libraries::CFunctionAbi::Interop)
            // A final member has no consumer-side override and no slot of its own.
            || fact
                .klib_body_declaration_modifiers
                .is_some_and(|modifiers| !modifiers.is_overridable())
        {
            return None;
        }
        let Some(SemanticCallableOwner::Classifier(owner)) = fact.declaration_owner else {
            return None;
        };
        let classifier = self.file.classifiers.classifier(owner)?;
        let identity = classifier.klib_identity.as_ref()?;
        // A class this unit declares dispatches through its own table; only a class published by
        // another unit enters the published one.
        if self.file.ir.class_id_by_name(owner).is_some_and(|class| {
            self.file.ir.classes[class as usize].ownership
                != krusty::ir::ClassOwnership::EarlierUnit
        }) {
            return None;
        }
        if fact
            .klib_body_class_contract
            .as_ref()
            .is_some_and(|contract| contract.proves_final_class(identity, owner))
        {
            // A final class has no consumer-side override. Keep its existing direct realization.
            return None;
        }
        let planned = match self.file.laid_out.planned_slots(identity) {
            Ok(Some(planned)) => planned,
            // Runtime/Kotlin library classes also carry exact KLIB identities, but no Native
            // source-object layout. They retain their existing runtime or direct realization.
            Ok(None) => return None,
            Err(reason) => return Some(Err(Unsupported::from(reason))),
        };
        let callee = match callee {
            Ok(callee) => callee,
            Err(reason) => return Some(Err(Unsupported::from(reason))),
        };
        let frame = match krusty::backend::published_dependency_member_frame(
            self.file.ir,
            site,
            &fact,
            &callee,
        ) {
            Ok(frame) => frame,
            Err(reason) => return Some(Err(Unsupported::from(reason))),
        };
        let (slot, slot_parameters, slot_result) = match self.file.slot_plan.table(owner) {
            Some(Ok(table)) => {
                let Some(&slot) = table.slots.get(&key) else {
                    return Some(Err(declined!(
                        "the selected overridable member slot of `{}`",
                        owner.render()
                    )));
                };
                let Some(PlannedSignature::Member {
                    parameters: slot_parameters,
                    result: slot_result,
                }) = self.file.slot_plan.slot_signature(table, slot)
                else {
                    return Some(Err(declined!(
                        "the selected member frame of `{}`",
                        owner.render()
                    )));
                };
                (slot, slot_parameters.to_vec(), slot_result)
            }
            Some(Err(reason)) => {
                return Some(Err(declined!(
                    "a published dispatch table for `{}` ({reason})",
                    owner.render()
                )))
            }
            // No class of this module extends the owner, so the module plan does not number it:
            // the layout its producer published numbers the member, and the declaration states the
            // frame the slot is called with.
            None => {
                let Some(&slot) = fact
                    .member_slot_identity()
                    .and_then(|member| planned.declarations.get(&member))
                else {
                    return Some(Err(declined!(
                        "the selected overridable member slot of `{}`",
                        owner.render()
                    )));
                };
                (
                    slot,
                    frame.declared_parameters.to_vec(),
                    frame.declared_result,
                )
            }
        };
        if frame.declared_parameters.as_ref() != slot_parameters.as_slice()
            || frame.declared_result != slot_result
        {
            return Some(Err(declined!(
                "a selected call frame that disagrees with the published slot for `{}`",
                owner.render()
            )));
        }
        let checked_result = frame.applied_result;
        let (physical_parameters, physical_result) =
            krusty::backend::class_tables::module_slots::carried(
                &fact.physical_params,
                fact.physical_ret,
                frame.suspend,
            );
        let mut physical_frame = vec![Ty::obj_name(owner)];
        physical_frame.extend(physical_parameters.iter().copied());
        let expected = match self.file.signature_of(&physical_frame, physical_result) {
            Ok(expected) => expected,
            Err(error) => return Some(Err(error)),
        };
        let mut slot_abi_parameters = Vec::with_capacity(slot_parameters.len() + 1);
        slot_abi_parameters.push(any());
        slot_abi_parameters.extend(slot_parameters.iter().copied());
        let expected_slot = match self.file.signature_of(&slot_abi_parameters, slot_result) {
            Ok(expected) => expected,
            Err(error) => return Some(Err(error)),
        };
        // The base slot can be abstract and therefore need no linked body of its own. The
        // physical signature is authenticated by the provider's frozen frame and the exact
        // declaration slot binding; a consumer override supplies the runtime vtable entry.
        if expected.call_conv != expected_slot.call_conv
            || expected.params != expected_slot.params
            || expected.returns != expected_slot.returns
        {
            return Some(Err(declined!(
                "a selected physical frame that disagrees with slot {slot} of `{}`",
                owner.render()
            )));
        }
        // The key must describe the selected declaration, not merely an equal-name member.
        let key_matches = match key {
            PlanKey::DependencyCallable(selected) => selected == target && slot_identity == target,
            PlanKey::DependencyGetter(selected) => selected == target && selected == slot_identity,
            PlanKey::DependencySetter(selected) => selected == slot_identity,
            _ => false,
        };
        if !key_matches {
            return Some(Err(declined!(
                "a mismatched selected dependency slot identity"
            )));
        }
        Some((|| {
            let object = self.reference(receiver)?;
            let arguments = self.arguments(args, &slot_parameters)?;
            if self.terminated {
                return Ok(None);
            }
            // A class the runtime also makes objects of answers an object it made through the
            // runtime entry point the exact declaration binds, and any other through the table.
            let signature = super::super::super::intrinsics::FunctionSignature::new(
                super::super::super::intrinsics::DeclarationOwner::classifier(owner),
                &fact.name,
                &frame.declared_parameters,
                frame.declared_result,
            );
            let runtime = self.runtime_member_entry(owner, Ty::obj_name(owner), signature);
            let produced = match runtime {
                Some((symbol, carried, answer)) if carried.len() == arguments.len() + 1 => {
                    let record = self.file.laid_out.get(owner).ok_or_else(|| {
                        declined!(
                            "the descriptor of `{}`, whose object is not laid out yet",
                            owner.render()
                        )
                    })?;
                    let descriptor = self.file.import_data(&record.descriptor)?;
                    let operands: Vec<(Value, Option<Ty>)> = arguments
                        .iter()
                        .zip(&slot_parameters)
                        .map(|(value, ty)| (*value, Some(*ty)))
                        .collect();
                    self.class_or_runtime_split(
                        descriptor,
                        object,
                        &operands,
                        slot_result,
                        super::lists::RuntimeEntry {
                            symbol,
                            carried: &carried,
                            answer,
                        },
                        |body, object| {
                            body.dispatch_through(
                                object,
                                model::Dispatch::Class(slot),
                                &slot_parameters,
                                slot_result,
                                &arguments,
                            )
                        },
                    )?
                }
                _ => self.dispatch_through(
                    object,
                    model::Dispatch::Class(slot),
                    &slot_parameters,
                    slot_result,
                    &arguments,
                )?,
            };
            let Some(value) = produced else {
                return Ok(None);
            };
            if physical_result == Ty::Unit {
                if checked_result != Ty::Unit {
                    return Err(declined!(
                        "a Unit member slot with a non-Unit selected result"
                    ));
                }
                return Ok(None);
            }
            self.convert(value, Some(physical_result), checked_result)
        })())
    }

    /// A call of one exact method of a class this file declares. The method is the callee's
    /// function, and the slot is that function's own slot. A dependency class's method that no
    /// table dispatches (a final member) has no slot, and the call runs the method itself.
    pub(super) fn own_class_member(
        &mut self,
        function: krusty::ir::FunId,
        owner: TypeName,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        // Every member of a value class is final: a call on its static type reaches the member
        // itself, and its receiver may be a runtime view, which carries no table of this class to
        // dispatch through.
        let class = self.file.ir.class_id_by_name(owner);
        if class.is_some_and(|class| self.file.ir.classes[class as usize].is_value) {
            return self.direct_method_call(function, receiver, args);
        }
        if let Some(class) = class {
            if let Some(realized) =
                self.class_or_runtime_member(class, class, function, receiver, args)
            {
                return realized;
            }
        }
        if self.file.model.is_direct(function) {
            return self.direct_method_call(function, receiver, args);
        }
        let Some(class) = class else {
            // No class of this file realizes the owner, so no table numbers the member: it is an
            // interface default the unit emitted for the `super` calls that name it, which run it
            // without dispatch.
            if self.file.functions[function as usize].is_some() {
                return self.direct_method_call(function, receiver, args);
            }
            return Err(declined!(
                "a member of `{}` this file does not declare",
                owner.render().replace('/', ".")
            ));
        };
        // A member the class's table does not dispatch is a direct call, as in a call through the
        // class itself.
        if self.file.model.is_direct(function)
            || !self.file.ir.classes[class as usize]
                .methods
                .contains(&function)
        {
            return self.direct_method_call(function, receiver, args);
        }
        if self.file.ir.is_final_class_member(class, function) {
            return self.final_class_member_call(function, receiver, args);
        }
        let key = super::super::super::classes::function_key(self.file.ir, class, function);
        let Some(through) = self.file.dispatch_of(class, &key) else {
            return Err(declined!(
                "a member of `{}` with no slot",
                owner.render().replace('/', ".")
            ));
        };
        let (params, ret) = {
            let declaration = &self.file.ir.functions[function as usize];
            (declaration.params.clone(), declaration.ret)
        };
        let object = self.reference(receiver)?;
        if self.terminated {
            return Ok(None);
        }
        let arguments = self.arguments(args, &params)?;
        if self.terminated {
            return Ok(None);
        }
        self.dispatch_in_class(class, object, through, &params, ret, &arguments)
    }

    /// A call through the receiver's vtable: `receiver.type.vtable[slot](receiver, args…)`.
    pub(super) fn dispatch(
        &mut self,
        receiver: Value,
        slot: u32,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        self.dispatch_through(
            receiver,
            model::Dispatch::Class(slot),
            params,
            ret,
            arguments,
        )
    }

    /// A call through one of the receiver's tables: its vtable by class slot —
    /// `receiver.type.vtable[slot](receiver, args…)` — or, for a module interface member or a
    /// function type, the stub the final link writes from every implementation in the program (see
    /// `native::interface_calls`).
    pub(super) fn dispatch_through(
        &mut self,
        receiver: Value,
        through: model::Dispatch,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        self.null_check(receiver)?;
        let mut all_params = vec![any()];
        all_params.extend_from_slice(params);
        let mut all_arguments = vec![receiver];
        all_arguments.extend_from_slice(arguments);
        let slot = match through {
            model::Dispatch::Class(slot) => slot,
            model::Dispatch::Interface(_) | model::Dispatch::Function(_) => {
                let stub = match through {
                    model::Dispatch::Function(operands) => {
                        super::super::super::interface_calls::function_stub_symbol(operands)
                    }
                    model::Dispatch::Interface(number) => {
                        super::super::super::interface_calls::stub_symbol(
                            self.file.module_name,
                            number,
                        )
                    }
                    model::Dispatch::Class(_) => unreachable!("matched above"),
                };
                let stub = self.file.import(&stub, &all_params, ret)?;
                let func_ref = self.func_ref(stub);
                let call = self.emit_call(func_ref, &all_arguments)?;
                return Ok(self.builder.inst_results(call).first().copied());
            }
        };
        let flags = trusted();
        let ty = self
            .builder
            .ins()
            .load(types::I64, flags, receiver, TYPE_OFFSET);
        let table = self
            .builder
            .ins()
            .load(types::I64, flags, ty, ktype::VTABLE as i32);
        let function = self
            .builder
            .ins()
            .load(types::I64, flags, table, (slot * 8) as i32);
        let signature = self.file.signature_of(&all_params, ret)?;
        let signature = self.builder.import_signature(signature);
        let call = self
            .builder
            .ins()
            .call_indirect(signature, function, &all_arguments);
        // A dispatched call is as able to throw as a direct one, and MORE able to be forgotten:
        // it is the one call this backend emits that does not go through `emit_call`. A `try`
        // whose body invokes a lambda is the common shape, and the exception walked straight out
        // of the `try` until this check existed.
        self.check_pending()?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// A call dispatched on the receiver's own type, named by the STATIC type it is made through:
    /// `Callee::Virtual`. The class or interface that declares the member fixes the slot number —
    /// `module_interfaces` gives an interface member one number that means the same thing in
    /// every implementation — so the slot is looked up on the DECLARING classifier and the vtable
    /// it indexes is the receiver's. That is what makes `class C(a: I) : I by a` work: the
    /// forwarder synthesized on `C` knows only `I`.
    pub(super) fn virtual_call(
        &mut self,
        owner: TypeName,
        name: &str,
        params: Option<&(Vec<Ty>, Ty)>,
        target: Option<krusty::ir::IrVirtualTarget>,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let class = self.file.class_of(owner, "a virtual call to a member of")?;
        let ir = self.file.ir;
        let unknown = || {
            format!(
                "a virtual call to an unknown member (`{}.{name}`)",
                owner.render().replace('/', ".")
            )
        };
        let methods = &ir.classes[class as usize].methods;
        // The member the checker selected, by its declaration: the owner's own or one it
        // inherits, whose key every table below its declaring class carries. Only a call that
        // names no module function or property (one a plugin synthesized, or a dependency member
        // the class overrides) is matched among the owner's methods by its signature.
        let fid = match target {
            Some(
                krusty::ir::IrVirtualTarget::Function(
                    krusty::fir::ResolvedFunctionOverrideTarget::Module(callable),
                )
                | krusty::ir::IrVirtualTarget::DelegatedFunction {
                    overridden: krusty::fir::ResolvedFunctionOverrideTarget::Module(callable),
                    ..
                },
            ) => ir
                .checked_callable_functions
                .get(&callable)
                .copied()
                .ok_or_else(unknown)?,
            Some(
                krusty::ir::IrVirtualTarget::PropertyGetter(
                    krusty::fir::ResolvedPropertyOverrideTarget::Module(property),
                )
                | krusty::ir::IrVirtualTarget::PropertySetter(
                    krusty::fir::ResolvedPropertyOverrideTarget::Module(property),
                )
                | krusty::ir::IrVirtualTarget::DelegatedPropertyGetter {
                    overridden: krusty::fir::ResolvedPropertyOverrideTarget::Module(property),
                    ..
                }
                | krusty::ir::IrVirtualTarget::DelegatedPropertySetter {
                    overridden: krusty::fir::ResolvedPropertyOverrideTarget::Module(property),
                    ..
                },
            ) => {
                let setter = matches!(
                    target,
                    Some(
                        krusty::ir::IrVirtualTarget::PropertySetter(_)
                            | krusty::ir::IrVirtualTarget::DelegatedPropertySetter { .. }
                    )
                );
                let accessor = match ir.local_property_layouts.get(&property) {
                    Some(krusty::ir::IrLocalPropertyLayout::Member {
                        getter,
                        setter: setter_function,
                        ..
                    }) => {
                        if setter {
                            *setter_function
                        } else {
                            *getter
                        }
                    }
                    Some(krusty::ir::IrLocalPropertyLayout::MemberExtension {
                        getter,
                        setter: setter_function,
                        ..
                    }) => {
                        if setter {
                            *setter_function
                        } else {
                            Some(*getter)
                        }
                    }
                    _ => None,
                };
                match accessor {
                    Some(accessor) => accessor,
                    None => {
                        return self.field_accessor_call(
                            class,
                            krusty::fir::ResolvedPropertyOverrideTarget::Module(property),
                            setter,
                            receiver,
                            args,
                            unknown,
                        );
                    }
                }
            }
            _ => {
                let declared = params.map(|(params, _)| params.as_slice());
                methods
                    .iter()
                    .copied()
                    .find(|&fid| {
                        let function = &ir.functions[fid as usize];
                        function.name == name
                            && declared.is_none_or(|params| function.params == params)
                    })
                    .ok_or_else(unknown)?
            }
        };
        let function = &ir.functions[fid as usize];
        if function.dispatch_receiver.is_none() {
            return Err(declined!("a virtual call to the static member `{name}`"));
        }
        let declaring = function
            .dispatch_receiver
            .and_then(|receiver| ir.class_id_by_name(receiver))
            .ok_or_else(unknown)?;
        if let Some(realized) = self.class_or_runtime_member(class, declaring, fid, receiver, args)
        {
            return realized;
        }
        let key = model::function_key(ir, declaring, fid);
        let Some(slot) = self.file.dispatch_of(class, &key) else {
            return Err(declined!("a virtual call with no dispatch slot (`{name}`)"));
        };
        // The ABI is the DECLARATION's, not the call site's: every override fills this slot with a
        // body compiled to the declaration's carriers, so an argument whose checked type is narrower
        // still crosses as what the slot expects.
        let carried = super::super::super::captures::carried_parameters(ir, fid);
        let ret = function.ret;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let arguments = self.arguments(args, &carried)?;
        if self.terminated {
            return Ok(None);
        }
        self.dispatch_in_class(class, object, slot, &carried, ret, &arguments)
    }

    /// [`Self::dispatch_through`] for a receiver whose static class is `class`: a class that cannot
    /// be extended holds in its own table the function every such receiver reaches, so that is
    /// called without reading the table.
    pub(super) fn dispatch_in_class(
        &mut self,
        class: ClassId,
        receiver: Value,
        through: model::Dispatch,
        params: &[Ty],
        ret: Ty,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        if let Some(direct) = self.exact_class_member(class, through) {
            return self.call_exact_member(receiver, direct, arguments);
        }
        self.dispatch_through(receiver, through, params, ret, arguments)
    }

    /// The function a class-table slot holds when the receiver's class is exactly `class`: the
    /// class has no subclasses, so the slot of its own table is the one every receiver reads.
    fn exact_class_member(&self, class: ClassId, through: model::Dispatch) -> Option<FuncId> {
        let model::Dispatch::Class(slot) = through else {
            return None;
        };
        if !self.file.ir.class_admits_no_subclass(class) {
            return None;
        }
        self.file
            .class_vtables
            .get(&class)?
            .get(slot as usize)
            .copied()
    }

    /// A call of `function`, which the receiver's class table holds, made without reading the table.
    fn call_exact_member(
        &mut self,
        receiver: Value,
        function: FuncId,
        arguments: &[Value],
    ) -> Result<Option<Value>, Unsupported> {
        self.null_check(receiver)?;
        let func_ref = self.func_ref(function);
        let mut all_arguments = vec![receiver];
        all_arguments.extend_from_slice(arguments);
        let call = self.emit_call(func_ref, &all_arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }

    /// A virtual call of a member property's default accessor, which has no function of its own: it
    /// dispatches through the accessor slot the class table gives that property, as a read or
    /// write of the property through the receiver's class does.
    fn field_accessor_call(
        &mut self,
        class: ClassId,
        target: krusty::fir::ResolvedPropertyOverrideTarget,
        setter: bool,
        receiver: u32,
        args: &[u32],
        unknown: impl Fn() -> String,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(krusty::ir::IrLocalPropertyLayout::Member { ty, .. }) = (match target {
            krusty::fir::ResolvedPropertyOverrideTarget::Module(property) => {
                self.file.ir.local_property_layouts.get(&property)
            }
            krusty::fir::ResolvedPropertyOverrideTarget::External(_) => None,
        }) else {
            return Err(unknown().into());
        };
        let role = if setter {
            model::AccessorRole::Setter
        } else {
            model::AccessorRole::Getter
        };
        let Some(slot) = self.file.dispatch_of(class, &role.key(target)) else {
            return Err(declined!(
                "a virtual call of a property accessor with no dispatch slot"
            ));
        };
        let (carried, ret) = if setter {
            (vec![*ty], Ty::Unit)
        } else {
            (Vec::new(), *ty)
        };
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let arguments = self.arguments(args, &carried)?;
        if self.terminated {
            return Ok(None);
        }
        self.dispatch_in_class(class, object, slot, &carried, ret, &arguments)
    }

    /// `super.p` and `super.p = v` — the selected declaration's own realization of a PROPERTY: the
    /// nearest one above the access, in the named class or in a class or interface it inherits from.
    ///
    /// Nothing here may dispatch. `super.p` is written inside the override of `p`, and reaching the
    /// slot would reach that override — which is the accessor doing the asking. So a source-written
    /// accessor of that declaration is called directly, and a default one is the field that class
    /// contributes: a distinct field from the override's, because an overriding `var` declares
    /// storage of its own and `super.b` is the reason a program can tell.
    fn direct_property(
        &mut self,
        target: krusty::fir::PropertyId,
        setter: bool,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let CheckedProperty::Member(class, index) = self.checked_property(&target)? else {
            return Err("a `super` access to a top-level property".into());
        };
        let name = self.file.ir.classes[class as usize].properties[index]
            .name
            .clone();
        match (setter, args) {
            (false, []) => self.direct_property_read(class, index, receiver),
            (true, [value]) => self
                .direct_property_write(class, index, receiver, *value)
                .map(|()| None),
            _ => Err(declined!(
                "a `super` access to `{name}` with {} operands",
                args.len()
            )),
        }
    }

    fn direct_property_read(
        &mut self,
        class: ClassId,
        index: usize,
        receiver: u32,
    ) -> Result<Option<Value>, Unsupported> {
        let property = self.file.ir.classes[class as usize].properties[index].clone();
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        if let Some(getter) = property.getter {
            let Some(id) = self.file.functions[getter as usize] else {
                return Err(declined!(
                    "a `super` read of the abstract `{}`",
                    property.name
                ));
            };
            let func_ref = self.func_ref(id);
            let call = self.emit_call(func_ref, &[object])?;
            return Ok(self.builder.inst_results(call).first().copied());
        }
        let Some(field) = property.backing_field else {
            return Err(declined!(
                "a `super` read of `{}`, which has neither storage nor a getter",
                property.name
            ));
        };
        let ty = self.file.ir.classes[class as usize].fields[field as usize].ty;
        self.load_field(object, class, field, ty)
    }

    fn direct_property_write(
        &mut self,
        class: ClassId,
        index: usize,
        receiver: u32,
        value: u32,
    ) -> Result<(), Unsupported> {
        let property = self.file.ir.classes[class as usize].properties[index].clone();
        // The setter takes the property's own type; a direct store takes the FIELD's, which is the
        // same rule `written_property_ty` states for an ordinary write.
        let target = match (property.setter, property.backing_field) {
            (Some(_), _) => property.ty,
            (None, Some(field)) => self.file.ir.classes[class as usize].fields[field as usize].ty,
            (None, None) => {
                return Err(declined!(
                    "a `super` write of `{}`, which has neither storage nor a setter",
                    property.name
                ));
            }
        };
        let Some(object) = self.receiver(receiver)? else {
            return Ok(());
        };
        let value = self.coerce(value, target)?;
        if self.terminated {
            return Ok(());
        }
        let Some(value) = value else {
            return Err(declined!("a `Unit` value assigned to `{}`", property.name));
        };
        if let Some(setter) = property.setter {
            let Some(id) = self.file.functions[setter as usize] else {
                return Err(declined!(
                    "a `super` write of the abstract `{}`",
                    property.name
                ));
            };
            let func_ref = self.func_ref(id);
            self.emit_call(func_ref, &[object, value])?;
            return Ok(());
        }
        let field = property.backing_field.expect("checked above");
        let offset = self.file.model.layout(class).fields[field as usize].offset as i32;
        self.builder.ins().store(trusted(), value, object, offset);
        Ok(())
    }

    /// A non-virtual call to the named class's own implementation: `super.f()`.
    pub(super) fn direct_call(
        &mut self,
        target: SuperTarget<'_>,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        use krusty::fir::ResolvedPropertyOverrideTarget::{External, Module};
        let SuperTarget {
            site,
            owner,
            name,
            kind,
            declaration,
            forwarder,
            parameters,
            result,
        } = target;
        if let Some(method) = forwarder.and_then(|forwarder| forwarder.function) {
            return self.enter_method(method, result, receiver, args);
        }
        let owner = forwarder.map_or(owner, |forwarder| forwarder.class);
        if self.file.ir.class_id_by_name(owner).is_none() {
            use krusty::backend::class_tables::module_slots::PlannedMember;
            use krusty::ir::IrSuperCallKind;
            let plan = self.file.slot_plan;
            let member = plan
                .super_member(owner, kind, declaration)
                .map_err(|reason| declined!("{reason}"))?;
            match (member, kind) {
                (
                    Some(PlannedMember::Slot {
                        slot,
                        parameters,
                        result: answered,
                    }),
                    _,
                ) => {
                    let entered = EnteredFunction {
                        function: self.file.inherited_entry(Some(owner), Some(slot), None)?,
                        parameters: parameters.to_vec(),
                        result: answered,
                    };
                    return self.enter(entered, result, receiver, args);
                }
                (Some(PlannedMember::Final), IrSuperCallKind::PropertyGetter(Module(property))) => {
                    let value = self.module_property_read(&property, Some(receiver), args)?;
                    return match (value, self.module_property_ty(&property), result) {
                        (Some(value), Some(declared), Some(result)) => {
                            self.convert(value, Some(declared), result)
                        }
                        _ => Ok(value),
                    };
                }
                (Some(PlannedMember::Final), IrSuperCallKind::PropertySetter(Module(property))) => {
                    let Some((&value, declared)) = args.split_last() else {
                        return Err(declined!("a `super` write of `{name}` without a value"));
                    };
                    self.module_property_write(&property, Some(receiver), declared, value)?;
                    return Ok(None);
                }
                (
                    Some(PlannedMember::Final),
                    IrSuperCallKind::PropertyGetter(External(_))
                    | IrSuperCallKind::PropertySetter(External(_)),
                ) => {
                    return Err(declined!(
                        "a `super` access to `{name}`, a dependency's property `{}` lays out no \
                         member for",
                        owner.render()
                    ));
                }
                (Some(PlannedMember::Final), IrSuperCallKind::Function) | (None, _) => {}
            }
        }
        // `kotlin.Any` and the bases the runtime lays out fill `Any`'s three slots with runtime
        // functions of their own, so a `super` call to one of those members is a call of the
        // function the base's slot holds. The call runs the declaration it selected, which the
        // qualifier may inherit from such a base through classes that do not override it.
        let implementer = self
            .selected_declaration_owner(declaration)
            .unwrap_or(owner);
        let runtime_slots = if kind != krusty::ir::IrSuperCallKind::Function {
            None
        } else if super::super::super::intrinsics::is_any(implementer) {
            Some(model::KOTLIN_ANY_SLOTS)
        } else {
            model::external_base(implementer).map(|base| base.any_slots)
        };
        if let Some(slots) = runtime_slots {
            let Some(member) = self.selected_any_member(declaration) else {
                return Err(declined!(
                    "a `super` call to `{}.{name}`, a member its runtime does not realize",
                    owner.render()
                ));
            };
            let symbol = slots[member.slot() as usize];
            let (params, ret) = any_member(symbol).expect("a runtime `kotlin.Any` slot");
            let mut arguments = vec![self.reference(receiver)?];
            for argument in args {
                arguments.push(self.reference(*argument)?);
            }
            if self.terminated {
                return Ok(None);
            }
            return self.runtime_call(symbol, &params, ret, &arguments);
        }
        if self.file.ir.class_id_by_name(implementer).is_none() {
            return self.laid_out_direct_call(
                SuperTarget {
                    site,
                    owner: implementer,
                    name,
                    kind,
                    declaration,
                    forwarder,
                    parameters,
                    result,
                },
                receiver,
                args,
            );
        }
        match kind {
            krusty::ir::IrSuperCallKind::PropertyGetter(Module(property)) => {
                return match self.inherited_accessor(
                    owner,
                    property,
                    model::AccessorRole::Getter,
                )? {
                    Some(method) => self.enter_method(method, result, receiver, args),
                    None => self.direct_property(property, false, receiver, args),
                };
            }
            krusty::ir::IrSuperCallKind::PropertySetter(Module(property)) => {
                return match self.inherited_accessor(
                    owner,
                    property,
                    model::AccessorRole::Setter,
                )? {
                    Some(method) => self.enter_method(method, result, receiver, args),
                    None => self.direct_property(property, true, receiver, args),
                };
            }
            krusty::ir::IrSuperCallKind::PropertyGetter(External(_))
            | krusty::ir::IrSuperCallKind::PropertySetter(External(_)) => {
                return Err(declined!(
                    "a `super` access to `{name}`, a dependency's property no class delegates"
                ));
            }
            krusty::ir::IrSuperCallKind::Function => {}
        }
        let ir = self.file.ir;
        // A dependency member is a method of a class this file materializes.
        let method = match declaration {
            Some(krusty::fir::ResolvedFunctionOverrideTarget::Module(source)) => {
                ir.checked_callable_functions.get(&source)
            }
            Some(krusty::fir::ResolvedFunctionOverrideTarget::External(member)) => {
                ir.dependency_methods.get(&member)
            }
            None => {
                return Err(declined!(
                    "a `super` call without a source declaration (`{name}`)"
                ))
            }
        };
        let Some(&selected) = method else {
            return Err(declined!("a `super` call to an unknown method (`{name}`)"));
        };
        // A class the call names may implement the selected interface member by delegation: the
        // call enters the method that class runs for it, not the interface's own body.
        let fid = self
            .inherited_function(owner, selected)?
            .unwrap_or(selected);
        self.enter_method(fid, result, receiver, args)
    }

    /// The method class `owner` runs for `function`, an interface's member it does not declare.
    fn inherited_function(
        &self,
        owner: TypeName,
        function: FunId,
    ) -> Result<Option<FunId>, Unsupported> {
        let ir = self.file.ir;
        let Some(declaring) = ir.functions[function as usize]
            .dispatch_receiver
            .and_then(|receiver| ir.class_id_by_name(receiver))
        else {
            return Ok(None);
        };
        let Some(class) =
            krusty::backend::class_tables::delegating_super_class(ir, owner, declaring)
        else {
            return Ok(None);
        };
        let key = model::function_key(ir, declaring, function);
        Ok(self.file.model.method(class, &key)?)
    }

    /// The method `owner` runs for an accessor of an interface's `property`, if it has one.
    fn inherited_accessor(
        &self,
        owner: TypeName,
        property: krusty::fir::PropertyId,
        role: model::AccessorRole,
    ) -> Result<Option<FunId>, Unsupported> {
        let CheckedProperty::Member(declaring, _) = self.checked_property(&property)? else {
            return Ok(None);
        };
        let ir = self.file.ir;
        let Some(class) =
            krusty::backend::class_tables::delegating_super_class(ir, owner, declaring)
        else {
            return Ok(None);
        };
        let key = role.key(krusty::fir::ResolvedPropertyOverrideTarget::Module(
            property,
        ));
        Ok(self.file.model.method(class, &key)?)
    }

    /// A direct call of method `fid` of this file on `receiver`, answering at `result`, the carrier
    /// of the declaration the call selected. The method entered may carry its result another way:
    /// a delegating class of `Channel<Int>` answers the `Int` where `Channel<E>` answers a box.
    fn enter_method(
        &mut self,
        fid: FunId,
        result: Option<Ty>,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let ir = self.file.ir;
        let Some(id) = self.file.functions[fid as usize] else {
            return Err(declined!(
                "a `super` call to the abstract method `{}`",
                ir.functions[fid as usize].name
            ));
        };
        let entered = EnteredFunction {
            function: id,
            parameters: super::super::super::captures::carried_parameters(ir, fid),
            result: ir.functions[fid as usize].ret,
        };
        self.enter(entered, result, receiver, args)
    }

    /// A direct call of `entered`, answering at `result`.
    fn enter(
        &mut self,
        entered: EnteredFunction,
        result: Option<Ty>,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let mut arguments = vec![object];
        arguments.extend(self.arguments(args, &entered.parameters)?);
        if self.terminated {
            return Ok(None);
        }
        let func_ref = self.func_ref(entered.function);
        let call = self.emit_call(func_ref, &arguments)?;
        let Some(value) = self.builder.inst_results(call).first().copied() else {
            return Ok(None);
        };
        match result {
            Some(result) => self.convert(value, Some(entered.result), result),
            None => Ok(Some(value)),
        }
    }

    /// `super.f()` to the default body of an interface another module declares: a call of the
    /// export that module publishes for the member, with the receiver first and the member's
    /// declared operands after it.
    fn interface_default_super_call(
        &mut self,
        super_target: SuperTarget<'_>,
        target: krusty::fir::ExternalCallableId,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let SuperTarget {
            owner,
            name,
            parameters: selected_parameters,
            result: selected_result,
            ..
        } = super_target;
        let selected_parameters = selected_parameters.as_deref().ok_or_else(|| {
            declined!("a `super` call to `{name}` without its checked parameters")
        })?;
        let selected_result = selected_result
            .ok_or_else(|| declined!("a `super` call to `{name}` without its checked result"))?;
        let outside = || {
            declined!(
                "a `super` call to the default `{name}` of `{}`, which its module does not export",
                owner.render()
            )
        };
        let fact = self.file.callables.callable(target).ok_or_else(outside)?;
        let identity = fact.dependency_callable.as_ref().ok_or_else(outside)?;
        let export = self
            .file
            .dependency_symbols
            .get(identity)
            .ok_or_else(outside)?;
        let parameters = export.signature.parameters().to_vec();
        let result = export.signature.result();
        if parameters.len() != args.len() + 1 || parameters.len() != selected_parameters.len() + 1 {
            return Err(declined!(
                "a `super` call to `{name}` whose operands disagree with its exported default"
            ));
        }
        let object = self
            .coerce(receiver, parameters[0])?
            .ok_or_else(|| declined!("a `Unit` receiver for a `super` call to `{name}`"))?;
        let mut arguments = vec![object];
        arguments.extend(self.arguments(args, &parameters[1..])?);
        if self.terminated {
            return Ok(None);
        }
        let id = self.file.import(&export.symbol, &parameters, result)?;
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        match self.builder.inst_results(call).first().copied() {
            Some(value) => self.convert(value, Some(result), selected_result),
            None => Ok(None),
        }
    }

    /// The class declaring the dependency declaration a `super` call selected.
    fn selected_declaration_owner(
        &self,
        declaration: Option<krusty::fir::ResolvedFunctionOverrideTarget>,
    ) -> Option<TypeName> {
        let Some(krusty::fir::ResolvedFunctionOverrideTarget::External(member)) = declaration
        else {
            return None;
        };
        match self.file.callables.callable(member)?.declaration_owner? {
            krusty::types::SemanticCallableOwner::Classifier(owner) => Some(owner),
            _ => None,
        }
    }

    /// Which of `Any`'s three members the dependency declaration a `super` call selected is.
    fn selected_any_member(
        &self,
        declaration: Option<krusty::fir::ResolvedFunctionOverrideTarget>,
    ) -> Option<AnyMember> {
        let Some(krusty::fir::ResolvedFunctionOverrideTarget::External(member)) = declaration
        else {
            return None;
        };
        krusty::backend::class_tables::any_member_of_declaration(
            self.file.callables.callable(member)?,
        )
    }

    /// `super.f()` to a method of a superclass an earlier file laid out, through the symbol its
    /// record names.
    fn laid_out_direct_call(
        &mut self,
        target: SuperTarget<'_>,
        receiver: u32,
        args: &[u32],
    ) -> Result<Option<Value>, Unsupported> {
        let SuperTarget {
            site,
            owner,
            name,
            kind,
            declaration,
            forwarder: _,
            parameters,
            result: selected_result,
        } = target;
        let selected_parameters = parameters.as_deref();
        let outside = || {
            declined!(
                "a `super` call to a method of `{}`, which is not declared in this file",
                owner.render()
            )
        };
        if kind != krusty::ir::IrSuperCallKind::Function {
            return Err(outside());
        }
        // An interface has no layout to record; its default body is the export its module
        // publishes for the member, which a `super` call enters directly.
        if let Some(krusty::fir::ResolvedFunctionOverrideTarget::External(target)) = declaration {
            if self.file.callables.callable(target).is_some_and(|fact| {
                fact.owner_is_interface
                    && fact.declaration_owner
                        == Some(krusty::types::SemanticCallableOwner::Classifier(owner))
            }) {
                return self.interface_default_super_call(
                    SuperTarget {
                        site,
                        owner,
                        name,
                        kind,
                        declaration,
                        forwarder: None,
                        parameters,
                        result: selected_result,
                    },
                    target,
                    receiver,
                    args,
                );
            }
        }
        let record = self.file.laid_out.get(owner).ok_or_else(outside)?;
        let (function, params, _) = match declaration {
            Some(krusty::fir::ResolvedFunctionOverrideTarget::Module(callable)) => {
                record.methods.get(&callable).cloned().ok_or_else(|| {
                    declined!(
                        "a `super` call to `{name}`, which the file declaring it does not export"
                    )
                })?
            }
            Some(krusty::fir::ResolvedFunctionOverrideTarget::External(target)) => {
                let fact = self.file.callables.callable(target).ok_or_else(outside)?;
                if !fact.is_member_function()
                    || fact.declaration_owner
                        != Some(krusty::types::SemanticCallableOwner::Classifier(owner))
                {
                    return Err(outside());
                }
                let identity = self
                    .file
                    .callables
                    .declaration_identity(target)
                    .ok_or_else(outside)?;
                let function = record
                    .published_methods
                    .get(identity)
                    .cloned()
                    .ok_or_else(|| {
                        declined!(
                            "a `super` call to `{name}`, which the file declaring it does not export"
                        )
                    })?;
                let selected_parameters = selected_parameters.ok_or_else(outside)?;
                let selected_result = selected_result.ok_or_else(outside)?;
                // A suspend member's selected frame already carries its continuation, which no
                // declaration instantiates; the source application is recorded beside the call.
                let (source_parameters, source_result, suspend) = match self
                    .file
                    .ir
                    .suspend_call_declarations
                    .get(&site)
                {
                    Some(krusty::ir::Callee::Super { params, ret, .. }) => {
                        let logical = self
                            .file
                            .ir
                            .suspend_calls
                            .get(&site)
                            .copied()
                            .ok_or_else(outside)?;
                        let (physical, completed) =
                            krusty::backend::class_tables::module_slots::carried(
                                params, *ret, true,
                            );
                        if logical != *ret
                            || physical.as_ref() != selected_parameters
                            || completed != selected_result
                        {
                            return Err(declined!(
                                    "a `super` call to `{name}` whose continuation frame disagrees with its source call"
                                ));
                        }
                        (params.as_slice(), *ret, true)
                    }
                    _ => (selected_parameters, selected_result, false),
                };
                let checked = krusty::ir::Callee::External {
                    delegated_forwarder: None,
                    target,
                    default_provider: None,
                    params: source_parameters.to_vec(),
                    ret: source_result,
                    substitutions: Vec::new(),
                    defaults: Vec::new(),
                    extension_receiver_parameter: None,
                    operator: None,
                };
                // The class application on this selected call is checked FIR data. Reuse the
                // shared dependency signature validator so a Base<Int> call cannot be compared
                // or emitted as if the producer declared Base<Int> rather than Base<T>.
                let instantiated =
                    krusty::backend::instantiate_dependency_signature(fact, &checked)
                        .map_err(Unsupported::from)?;
                if instantiated.parameters.as_ref() != source_parameters
                    || instantiated.result != source_result
                {
                    return Err(declined!(
                        "a `super` call to `{name}` whose checked class application disagrees with its declaration"
                    ));
                }
                let parameters = fact
                    .declared_params
                    .as_deref()
                    .unwrap_or(fact.params.as_slice());
                let carried = krusty::backend::class_tables::module_slots::carried;
                let (parameters, _) = carried(parameters, source_result, suspend);
                let parameters = parameters.into_vec();
                let (physical_parameters, physical_result) =
                    carried(&fact.physical_params, fact.physical_ret, suspend);
                if parameters.len() != selected_parameters.len()
                    || physical_parameters.len() != parameters.len()
                {
                    return Err(declined!(
                        "a `super` call to `{name}` whose declared and physical frames disagree"
                    ));
                }
                let mut expected_parameters = Vec::with_capacity(physical_parameters.len() + 1);
                expected_parameters.push(Ty::obj_name(owner));
                expected_parameters.extend(physical_parameters.iter().copied());
                let expected = self
                    .file
                    .signature_of(&expected_parameters, physical_result)?;
                let ObjectFunction::Linked { signature, .. } = &function else {
                    return Err(outside());
                };
                if signature.call_conv != expected.call_conv
                    || signature.params != expected.params
                    || signature.returns != expected.returns
                {
                    return Err(declined!(
                        "a `super` call to `{name}` whose selected semantic frame differs from the published Native frame"
                    ));
                }
                let id = self.file.import_object_function(&function)?;
                let object = self
                    .coerce(receiver, Ty::obj_name(owner))?
                    .ok_or_else(|| declined!("a `Unit` receiver for a `super` call to `{name}`"))?;
                let mut arguments = vec![object];
                arguments.extend(self.arguments(args, &parameters)?);
                if self.terminated {
                    return Ok(None);
                }
                let func_ref = self.func_ref(id);
                let call = self.emit_call(func_ref, &arguments)?;
                if physical_result == Ty::Unit {
                    if selected_result != Ty::Unit {
                        return Err(declined!(
                            "a `super` call to `{name}` whose selected result disagrees with its physical result"
                        ));
                    }
                    return Ok(None);
                }
                let Some(value) = self.builder.inst_results(call).first().copied() else {
                    return Err(declined!(
                        "a `super` call to `{name}` whose linked method has no result"
                    ));
                };
                return self.convert(value, Some(physical_result), selected_result);
            }
            None => return Err(outside()),
        };
        let id = self.file.import_object_function(&function)?;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let mut arguments = vec![object];
        arguments.extend(self.arguments(args, &params)?);
        if self.terminated {
            return Ok(None);
        }
        let func_ref = self.func_ref(id);
        let call = self.emit_call(func_ref, &arguments)?;
        Ok(self.builder.inst_results(call).first().copied())
    }
}
