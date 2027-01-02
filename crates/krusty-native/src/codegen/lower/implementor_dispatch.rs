//! Dispatch for dependency members whose receiver may be implemented by a class in this file.
//!
//! Runtime entry points only understand runtime-owned objects. These operations test each known
//! source implementor once and enter its own slot before falling through to the runtime shape.

use super::lists::RuntimeEntry;
use super::objects::TYPE_OFFSET;
use super::*;
use krusty::ir::function_bridge_parameters::BridgeArgumentCheck;

/// One interface-member call: the receiver, the arguments, the answer the site asked for, and the
/// member's realized parameter types. Those four travel together from the call site into the
/// dispatch.
pub(super) struct InterfaceMemberCall<'a> {
    pub(super) receiver: u32,
    pub(super) args: &'a [u32],
    pub(super) ret: Ty,
    pub(super) physical: &'a [Ty],
}

/// How the runtime realizes an interface member on an instance of a class it makes.
enum RuntimeCall {
    /// A runtime function with the receiver and each operand in its own physical frame.
    Function {
        symbol: &'static str,
        parameters: Vec<Ty>,
        result: Ty,
    },
    /// A runtime function of a range, taking the range's own element carrier.
    Range(super::ranges::RuntimeRangeMember),
}

/// How to recognize the runtime representation that implements a member.
enum RuntimeReceiver {
    Descriptor(&'static str),
    Predicate(&'static str),
}

/// An interface implementation supplied by the runtime.
struct RuntimeImplementation {
    receiver: RuntimeReceiver,
    call: RuntimeCall,
}

/// The signature of a checked function or property getter selected for an interface stub.
pub(super) enum DependencyInterfaceMember<'a> {
    Function(super::super::super::intrinsics::FunctionSignature<'a>),
    Getter(super::super::super::intrinsics::FunctionSignature<'a>),
}

/// The link stub of one dependency interface member: its number, and the parameters and result
/// the member declares, which the stub takes and answers.
pub(super) struct InterfaceStub<'a> {
    pub(super) number: u32,
    pub(super) params: &'a [Ty],
    pub(super) ret: Ty,
}

/// A class of this file that implements a dependency declaration, and the slot it does it in.
/// A class of another file of the module is an arm too: an arm names its class by descriptor.
pub(super) struct ImplementorArm {
    descriptor: DataId,
    /// Whether no class can extend the arm's class, so an instance test of it is a comparison of
    /// the receiver's own descriptor: a final class of this file with no subclass beside it.
    exact: bool,
    slot: u32,
    params: Vec<ParameterBoundary>,
    declared_ret: Ty,
    ret: Ty,
}

/// One parameter of an implementor's arm, at both of its types. The call site hands the operand to
/// the DEPENDENCY declaration, whose parameter may be a type parameter the implementor fixes:
/// `Comparable<II>.compareTo` takes a `T`, carried as a reference, where `II.compareTo` takes the
/// `II` value. The operand crosses that declared boundary first and becomes the implementation's
/// type from there, as it would through the bridge a virtual call reaches.
pub(super) struct ParameterBoundary {
    pub(super) declared: Ty,
    pub(super) implementation: Ty,
    pub(super) check: BridgeArgumentCheck,
}

impl<'a, 'b, 'c> BodyLowering<'a, 'b, 'c> {
    /// Whether `class` is final and no class of this file extends it, which is when an instance
    /// test of it can only be answered by the receiver's own descriptor.
    fn class_has_no_subclass(&self, class: ClassId) -> bool {
        let ir = self.file.ir;
        let declared = &ir.classes[class as usize];
        !declared.is_open
            && !declared.is_abstract
            && !declared.is_interface
            && !ir
                .classes
                .iter()
                .any(|other| other.superclass == declared.fq_name)
    }

    /// Whether `object` is an instance of the class `descriptor` describes, answered as a Boolean.
    /// A class nothing extends is the receiver's own descriptor and is compared in place; any
    /// other is the runtime's walk of the receiver's supertypes.
    fn is_instance_of_class(
        &mut self,
        object: Value,
        descriptor: DataId,
        exact: bool,
    ) -> Result<Value, Unsupported> {
        let address = self.data_address(descriptor);
        if !exact {
            return Ok(self
                .runtime_call(
                    "kt_is_instance",
                    &[any(), any()],
                    Ty::Boolean,
                    &[object, address],
                )?
                .expect("`kt_is_instance` returns a Boolean"));
        }
        let loaded = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.append_block_param(done, types::I8);
        let absent = self.builder.ins().iconst(types::I8, 0);
        let is_null = self.is_null(object);
        self.builder
            .ins()
            .brif(is_null, done, &[absent.into()], loaded, &[]);
        self.continue_in(loaded);
        self.builder.seal_block(loaded);
        let own = self
            .builder
            .ins()
            .load(types::I64, trusted(), object, TYPE_OFFSET);
        let same = self.builder.ins().icmp(IntCC::Equal, own, address);
        self.builder.ins().jump(done, &[same.into()]);
        self.builder.switch_to_block(done);
        self.builder.seal_block(done);
        Ok(self.builder.block_params(done)[0])
    }

    /// The slot that implements one exact dependency declaration in `class`, each parameter paired
    /// with `declared`, the parameter types the dependency declaration states.
    ///
    /// Common IR already joined an override to its provider-owned callable identity. Consuming that
    /// edge keeps same-name/same-arity overloads distinct and avoids repeating overload selection in
    /// the backend.
    pub(super) fn external_override_slot(
        &self,
        class: ClassId,
        overridden: krusty::fir::ExternalCallableId,
        declared: &[Ty],
    ) -> Option<ImplementorArm> {
        let ir = self.file.ir;
        // The class's own override, else the one it inherits from its nearest superclass in this
        // file that has one, as a getter's is found.
        let target = krusty::fir::ResolvedFunctionOverrideTarget::External(overridden);
        let mut at = Some(class);
        let edge = loop {
            let id = at?;
            if let Some(edge) = ir
                .function_overrides
                .get(&ir.classes[id as usize].fq_name)
                .into_iter()
                .flatten()
                .find(|edge| edge.overridden == target)
            {
                break edge;
            }
            at = self.file.model.layout(id).superclass;
        };
        let function = edge.implementation_function.or_else(|| {
            let krusty::fir::ResolvedFunctionOverrideTarget::Module(callable) = edge.implementation
            else {
                return None;
            };
            ir.checked_callable_functions.get(&callable).copied()
        })?;
        let owner = ir.class_id_by_name(edge.implementation_owner)?;
        let key = super::super::super::classes::function_key(ir, owner, function);
        let slot = self.file.model.slot(class, &key)?;
        let declaration = &ir.functions[function as usize];
        // An override takes the parameters of what it overrides, so a count that differs is a
        // declaration this pairing does not describe.
        if declaration.params.len() != declared.len() {
            return None;
        }
        let checks = ir.override_bridge_checks(self.file.classifiers, edge, Some(function));
        let params = declared
            .iter()
            .zip(&declaration.params)
            .enumerate()
            .map(|(index, (&declared, &implementation))| ParameterBoundary {
                declared,
                implementation,
                check: checks
                    .get(index)
                    .copied()
                    .unwrap_or(BridgeArgumentCheck::None),
            })
            .collect();
        Some(ImplementorArm {
            descriptor: self.file.classes[class as usize].descriptor,
            exact: self.class_has_no_subclass(class),
            slot,
            params,
            declared_ret: edge.declared_result,
            ret: declaration.ret,
        })
    }

    /// The slot of `class`'s getter overriding the dependency property whose getter is
    /// `overridden`: the class registers the overridden declaration's identity at the slot of its
    /// own accessor, which answers the override's own type; the call site converts it to the one
    /// the declaration states.
    pub(super) fn external_property_getter_slot(
        &self,
        class: ClassId,
        overridden: krusty::fir::ExternalCallableId,
    ) -> Option<ImplementorArm> {
        let target = krusty::fir::ResolvedPropertyOverrideTarget::External(overridden);
        let ir = self.file.ir;
        let mut at = Some(class);
        let (declared_ret, implementation) = loop {
            let Some(id) = at else {
                // A class a dependency declares that this unit materializes holds its accessors as
                // methods, so a function override edge names the getter it implements.
                return self.external_override_slot(class, overridden, &[]);
            };
            if let Some(edge) = ir
                .property_overrides
                .get(&ir.classes[id as usize].fq_name)
                .into_iter()
                .flatten()
                .find(|edge| edge.overridden == target)
            {
                break (edge.declared_type, edge.implementation_type);
            }
            at = self.file.model.layout(id).superclass;
        };
        let slot = self
            .file
            .model
            .slot(class, &crate::classes::SlotKey::Getter(target))?;
        Some(ImplementorArm {
            descriptor: self.file.classes[class as usize].descriptor,
            exact: self.class_has_no_subclass(class),
            slot,
            params: Vec::new(),
            declared_ret,
            ret: implementation,
        })
    }

    /// The slot of `class`, a class another file of the module declares, that holds the member
    /// realizing the dependency property getter `overridden`, answering `declared`: an override
    /// or a delegation forwarder, at the slot the module plan numbers for every file alike. `None`
    /// where the plan has no table for the class, no slot for the member, or a slot whose carrier
    /// is not the declaration's.
    pub(super) fn planned_property_getter_slot(
        &mut self,
        class: krusty::types::TypeName,
        overridden: krusty::fir::ExternalCallableId,
        declared: Ty,
    ) -> Result<Option<ImplementorArm>, Unsupported> {
        let plan = self.file.slot_plan;
        let Some(Ok(table)) = plan.table(class) else {
            return Ok(None);
        };
        let Some(key) = self
            .file
            .module_facts
            .classes()
            .dependency_getter_implementation(class, overridden)
        else {
            return Ok(None);
        };
        let Some(&slot) = table.slots.get(&key) else {
            return Ok(None);
        };
        let Some(krusty::backend::class_tables::module_slots::PlannedSignature::Member {
            parameters: [],
            result,
        }) = plan.slot_signature(table, slot)
        else {
            return Ok(None);
        };
        if self.carrier(result) != self.carrier(declared) {
            return Ok(None);
        }
        let Some(descriptor) = self.file.type_descriptor(Ty::obj_name(class))? else {
            return Ok(None);
        };
        Ok(Some(ImplementorArm {
            descriptor,
            exact: false,
            slot,
            params: Vec::new(),
            declared_ret: declared,
            ret: result,
        }))
    }

    /// A call of a dependency interface member this file does not implement. The link joins the
    /// stub to the implementation a dependency object recorded under the same identity. An
    /// object the runtime makes records nothing, so one whose class implements the interface is
    /// tested for first and handed to the runtime function realizing the member on it.
    pub(super) fn dependency_interface_stub(
        &mut self,
        identity: Vec<u8>,
        member: DependencyInterfaceMember<'_>,
        receiver: u32,
        args: &[u32],
        params: &[Ty],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let (signature, property) = match member {
            DependencyInterfaceMember::Function(signature) => (signature, None),
            DependencyInterfaceMember::Getter(signature) => (signature, Some(signature.name)),
        };
        let (number, declared_member_params) =
            self.interface_stub_number(identity, &signature, params)?;
        let receiver_type = self.checked_type(receiver);
        let runtime = self.runtime_implementations(signature, receiver_type, property)?;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        self.null_check(object)?;
        let arguments = self.arguments(args, params)?;
        if self.terminated {
            return Ok(None);
        }
        let applied_operands: Vec<(Value, Option<Ty>)> = arguments
            .iter()
            .zip(params)
            .map(|(&value, &param)| (value, Some(parameter_slot(param))))
            .collect();
        // Runtime and linked implementations receive the same declared interface frame.
        let Some(crossed) =
            self.dependency_interface_arguments(&applied_operands, &declared_member_params)?
        else {
            return Ok(None);
        };
        let operands: Vec<(Value, Option<Ty>)> = crossed
            .iter()
            .zip(&declared_member_params)
            .map(|(&value, &param)| (value, Some(parameter_slot(param))))
            .collect();
        let declared_ret = signature.ret;
        // A collection the runtime made records no implementation, so it is asked for first.
        let collection = receiver_type
            .filter(|&ty| self.file.mapped_collection(ty).is_some())
            .and_then(|ty| {
                super::lists::collection_runtime_member(self.file, ty, signature, params)
                    .or_else(|| self.iteration_protocol_member(ty, signature))
            })
            .filter(|(_, carried, _)| carried.len() == args.len() + 1);
        if let Some((symbol, carried, answer)) = collection {
            return self.collection_interface_call(
                "kt_is_runtime_collection",
                RuntimeEntry {
                    symbol,
                    carried: &carried,
                    answer,
                },
                InterfaceStub {
                    number,
                    params: &declared_member_params,
                    ret: declared_ret,
                },
                object,
                &applied_operands,
                ret,
            );
        }
        let produced = self.dispatch_runtime_implementations(
            &runtime,
            object,
            &operands,
            declared_ret,
            |body| {
                body.dispatch_through(
                    object,
                    model::Dispatch::Interface(number),
                    &declared_member_params,
                    declared_ret,
                    &crossed,
                )
            },
        )?;
        self.dependency_interface_result(produced, declared_ret, ret)
    }

    /// Call the link stub `number` with `operands`. The stub takes the declaration's own ABI,
    /// whatever types the call applies: an applied primitive or value class crosses into the
    /// declared (erased) parameter and the declared result back into the applied one, as through
    /// a bridge.
    fn dispatch_through_stub(
        &mut self,
        object: Value,
        number: u32,
        operands: &[(Value, Option<Ty>)],
        declared_params: &[Ty],
        declared_ret: Ty,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let Some(declared_arguments) =
            self.dependency_interface_arguments(operands, declared_params)?
        else {
            return Ok(None);
        };
        let produced = self.dispatch_through(
            object,
            model::Dispatch::Interface(number),
            declared_params,
            declared_ret,
            &declared_arguments,
        )?;
        self.dependency_interface_result(produced, declared_ret, ret)
    }

    /// Cross each applied operand into the interface declaration's frame before dispatch.
    fn dependency_interface_arguments(
        &mut self,
        operands: &[(Value, Option<Ty>)],
        declared_params: &[Ty],
    ) -> Result<Option<Vec<Value>>, Unsupported> {
        let mut declared_arguments = Vec::with_capacity(operands.len());
        for (&(value, applied), &declared) in operands.iter().zip(declared_params) {
            let Some(converted) = self.convert(value, applied, parameter_slot(declared))? else {
                return Ok(None);
            };
            declared_arguments.push(converted);
        }
        Ok(Some(declared_arguments))
    }

    /// Cross the merged declared result back to the site's applied result, including Unit.
    fn dependency_interface_result(
        &mut self,
        produced: Option<Value>,
        declared_ret: Ty,
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        if self.terminated {
            return Ok(None);
        }
        match produced {
            Some(value) => self.convert(value, Some(declared_ret), ret),
            None => self.unit_where_wanted(ret),
        }
    }

    /// The number of the link stub for the dependency interface member `identity`, called with
    /// `params`, and the parameters the member declares, which the stub takes.
    pub(super) fn interface_stub_number(
        &mut self,
        identity: Vec<u8>,
        signature: &super::super::super::intrinsics::FunctionSignature<'_>,
        params: &[Ty],
    ) -> Result<(u32, Vec<Ty>), Unsupported> {
        let mut declared_member_params = signature.params.to_vec();
        if let Some(receiver) = signature.receiver {
            if signature.context_count > declared_member_params.len() {
                return Err(declined!(
                    "the dependency interface member `{}` has malformed context parameters",
                    signature.name
                ));
            }
            declared_member_params.insert(signature.context_count, receiver);
        }
        if declared_member_params.len() != params.len() {
            return Err(declined!(
                "the dependency interface member `{}` is applied to {} parameters but declares {}",
                signature.name,
                params.len(),
                declared_member_params.len()
            ));
        }
        if let Some(reason) = self.file.unimplementable_interface_members.get(&identity) {
            return Err(declined!("{reason}"));
        }
        Ok((
            self.file.dependency_interface_number(identity),
            declared_member_params,
        ))
    }

    /// A read of a dependency interface's abstract property this file finds no other realization
    /// for (`Continuation.context` of a continuation another file or module made): its getter's
    /// stub, which the link joins to the getter each implementing class recorded under the
    /// property's identity, as a function member's stub is joined.
    pub(super) fn dependency_interface_getter(
        &mut self,
        operation: &IrCheckedOperation,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let access = self.file.callables.dependency_accessor(operation)?;
        let realization = access.callable;
        if access.writes()
            || !access.dispatches()
            || !access.substitutions().is_empty()
            || !realization.owner_is_interface
            || realization.kind != krusty::libraries::ExternalCallableKind::Member
            || realization.member_realization != krusty::libraries::MemberRealization::Dispatch
            || realization.compiler_operation().is_some()
        {
            return None;
        }
        let receiver = access.receiver?;
        let accessor = realization.dependency_callable.as_ref()?;
        let identity =
            krusty::backend::interface_identity::property_member_identity(accessor, false)?;
        let IrCheckedOperation::ExternalPropertyRead { result, .. } = operation else {
            return None;
        };
        let owner = super::super::super::intrinsics::DeclarationOwner::callable(
            realization.physical_owner,
            realization.declaration_owner,
        );
        let name = access.property.name.to_string();
        let declared_ret = realization.declared_ret.unwrap_or(realization.ret);
        let signature = super::super::super::intrinsics::FunctionSignature::new(
            owner,
            &name,
            &[],
            declared_ret,
        )
        .with_overridden(&realization.overridden_declarations);
        Some(self.dependency_interface_stub(
            identity,
            DependencyInterfaceMember::Getter(signature),
            receiver,
            &[],
            &[],
            *result,
        ))
    }

    /// Hand `object` to the runtime function of the first of `runtime`'s classes it is an instance
    /// of, with `operands` (each value and its physical type), answering `answer`; an object of
    /// none of them is `otherwise`'s.
    fn dispatch_runtime_implementations(
        &mut self,
        runtime: &[RuntimeImplementation],
        object: Value,
        operands: &[(Value, Option<Ty>)],
        answer: Ty,
        otherwise: impl FnOnce(&mut Self) -> Result<Option<Value>, Unsupported>,
    ) -> Result<Option<Value>, Unsupported> {
        if runtime.is_empty() {
            return otherwise(self);
        }
        self.null_check(object)?;
        let merge = self.builder.create_block();
        let carried = self.carrier(answer);
        if let Some(clif) = carried.clif() {
            self.builder.append_block_param(merge, clif);
        }
        for implementation in runtime {
            let matches = match implementation.receiver {
                RuntimeReceiver::Descriptor(symbol) => {
                    let descriptor = self.file.import_data(symbol)?;
                    let type_address = self.data_address(descriptor);
                    self.runtime_call(
                        "kt_is_instance",
                        &[any(), any()],
                        Ty::Boolean,
                        &[object, type_address],
                    )?
                }
                RuntimeReceiver::Predicate(symbol) => {
                    self.runtime_call(symbol, &[any()], Ty::Boolean, &[object])?
                }
            }
            .expect("a runtime receiver test returns a Boolean");
            let made = self.builder.create_block();
            let rest = self.builder.create_block();
            self.builder.ins().brif(matches, made, &[], rest, &[]);

            self.continue_in(made);
            self.builder.seal_block(made);
            let produced = match &implementation.call {
                RuntimeCall::Function {
                    symbol,
                    parameters,
                    result,
                } => {
                    if parameters.len() != operands.len() + 1 {
                        return Err("a runtime member with an invalid operand count".into());
                    }
                    self.runtime_entry_call(
                        RuntimeEntry {
                            symbol,
                            carried: parameters,
                            answer: *result,
                        },
                        object,
                        operands,
                        answer,
                    )?
                }
                RuntimeCall::Range(member) => {
                    self.runtime_range_call(member, object, operands, answer)?
                }
            };
            self.jump_to_merge(merge, carried, produced);
            self.continue_in(rest);
            self.builder.seal_block(rest);
        }
        let produced = otherwise(self)?;
        self.jump_to_merge(merge, carried, produced);

        self.builder.switch_to_block(merge);
        self.builder.seal_block(merge);
        Ok(carried.clif().map(|_| self.builder.block_params(merge)[0]))
    }

    /// Each class the runtime makes that implements the interface declaring `signature`, as the
    /// descriptor its instances carry and the runtime function realizing the member on one. A
    /// class implementing it with no such function declines: a call through the interface could
    /// reach an instance nothing implements the member of. A receiver typed as a range the runtime
    /// makes adds that range, whose functions take the element's own carrier.
    fn runtime_implementations(
        &self,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        receiver: Option<Ty>,
        property: Option<&str>,
    ) -> Result<Vec<RuntimeImplementation>, Unsupported> {
        // The text index entry also accepts objects with an installed walk thunk. Other objects
        // still reach the linked declaration, including types whose thunk is unavailable here.
        let indexed_text = super::super::super::intrinsics::scalar_member(
            signature.owner,
            signature.name,
            signature.params,
        )
        .filter(|(symbol, _, result)| {
            *symbol == "kt_string_get"
                && *result == signature.ret
                && signature.receiver.is_none()
                && signature.context_count == 0
        });
        if let Some((symbol, parameters, result)) = indexed_text {
            return Ok(vec![RuntimeImplementation {
                receiver: RuntimeReceiver::Predicate("kt_has_text_index"),
                call: RuntimeCall::Function {
                    symbol,
                    parameters,
                    result,
                },
            }]);
        }
        // `CharSequence.length` reads the same runtime text as `get`: through the walk thunk of any
        // object that has one, and the linked declaration for the rest.
        if signature.params.is_empty()
            && signature.ret == Ty::Int
            && signature.owner.semantic_classifier().is_some_and(|owner| {
                owner == krusty::types::type_name("kotlin/CharSequence")
                    && super::super::super::intrinsics::is_non_string_text_length(
                        owner,
                        signature.name,
                    )
            })
        {
            return Ok(vec![RuntimeImplementation {
                receiver: RuntimeReceiver::Predicate("kt_has_text_index"),
                call: RuntimeCall::Function {
                    symbol: "kt_string_length",
                    parameters: vec![any()],
                    result: Ty::Int,
                },
            }]);
        }
        // `CharSequence.subSequence` of a string or a builder is the runtime's cut, a `String`,
        // which is the declared `CharSequence`. Every other object runs its own member.
        if signature.name == "subSequence"
            && signature.params == [Ty::Int, Ty::Int]
            && signature
                .owner
                .semantic_classifier()
                .is_some_and(|owner| owner == krusty::types::type_name("kotlin/CharSequence"))
        {
            return Ok(vec![RuntimeImplementation {
                receiver: RuntimeReceiver::Predicate("kt_has_text_storage"),
                call: RuntimeCall::Function {
                    symbol: "kt_string_substring",
                    parameters: vec![any(), Ty::Int, Ty::Int],
                    result: Ty::String,
                },
            }]);
        }
        let mut implementations = Vec::new();
        if super::super::super::intrinsics::is_comparable_compare_to(signature) {
            implementations.push(RuntimeImplementation {
                receiver: RuntimeReceiver::Predicate("kt_has_builtin_order"),
                call: RuntimeCall::Function {
                    symbol: "kt_compare_any",
                    parameters: vec![any(), any()],
                    result: Ty::Int,
                },
            });
        }
        for (class, descriptor) in super::classifier_shapes::runtime_member_classes() {
            let Some(interface) = signature.owner.semantic_classifier() else {
                break;
            };
            if !self.file.is_subclassifier(class, interface) {
                continue;
            }
            let (symbol, parameters, result) =
                super::super::super::intrinsics::runtime_implementation(class, signature)
                    .ok_or_else(|| {
                        declined!(
                            "the member `{}.{}` of the runtime's `{}`",
                            interface.render().replace('/', "."),
                            signature.name,
                            class.render().replace('/', ".")
                        )
                    })?;
            implementations.push(RuntimeImplementation {
                receiver: RuntimeReceiver::Descriptor(descriptor),
                call: RuntimeCall::Function {
                    symbol,
                    parameters,
                    result,
                },
            });
        }
        if let Some(receiver) = receiver {
            implementations.extend(
                super::ranges::runtime_range_members(receiver, signature, property)
                    .into_iter()
                    .map(|member| RuntimeImplementation {
                        receiver: RuntimeReceiver::Descriptor(member.descriptor),
                        call: RuntimeCall::Range(member),
                    }),
            );
        }
        Ok(implementations)
    }

    /// Whether `internal`'s member stays with the runtime, rather than a direct implementor call.
    ///
    /// A closed range and a collection are worn by objects the runtime builds and by classes of this
    /// file, so a member of either is dispatched below: each class of this file, then the runtime
    /// function that realizes the member on an instance the runtime makes. A special
    /// bridge (`contains`, `remove`, `indexOf`, `Map.remove`) is dispatched the same way, and an
    /// argument that is not the override's element answers the bridge's rejection (`false`, `-1`
    /// or `null`) instead of being cast. Only a `Map` read whose runtime entry point applies the
    /// bridge itself through the program class's thunks (`Map.get`) stays with the runtime.
    fn runtime_owns_member(
        &self,
        internal: krusty::types::TypeName,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
    ) -> bool {
        self.file
            .mapped_collection(Ty::obj_name(internal))
            .is_some_and(|collection| {
                collection.has_special_bridge(signature.name)
                    && super::super::super::intrinsics::map_thunk_guards_bridge(
                        collection,
                        signature.name,
                    )
            })
    }

    /// A dependency member called on a receiver whose static type is a class of this file that
    /// overrides it, such as the forwarder a `by` delegation generates for an inherited
    /// `Comparable.compareTo`. The class's slot holds the member for it and every subclass, so the
    /// call dispatches there, as a call through the class's own declaration would.
    pub(super) fn source_class_member(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        call: InterfaceMemberCall<'_>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let internal = self
            .checked_type(call.receiver)?
            .non_null()
            .obj_internal()?;
        let class = self
            .file
            .ir
            .class_id_by_name(internal)
            .filter(|&class| !self.file.ir.classes[class as usize].is_interface)?;
        let arm = self.external_override_slot(class, target, signature.params)?;
        Some(self.dependency_interface_dispatch(&[arm], &[], call, false, None, None))
    }

    /// Dispatch one dependency interface member by the exact override edge each implementor
    /// published. An implementor without that edge in this file is reached through the member's
    /// link stub; with no stub, the call is left to the paths that already know the member. This
    /// does not recover an implementation by its name. A member the runtime also answers is left
    /// there too.
    ///
    /// `stub` is the member's KLIB identity and the parameters a call applies to it. An object
    /// another file or module made, which none of these classes is, reaches the member through its
    /// link stub, as a call this file does not implement does.
    pub(super) fn dependency_interface_member(
        &mut self,
        internal: krusty::types::TypeName,
        target: krusty::fir::ExternalCallableId,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        call: InterfaceMemberCall<'_>,
        stub: Option<(Vec<u8>, &[Ty])>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        if self.runtime_owns_member(internal, signature) {
            return None;
        }
        let declared = self.file.implementors_of(internal);
        // With no class of its own behind the type (a dependency body realized apart from the
        // classes that inherit it), the interface stub still reaches every implementation record.
        if declared.is_empty() && stub.is_none() {
            return None;
        }
        let implementors: Vec<ImplementorArm> = declared
            .iter()
            .filter_map(|&class| self.external_override_slot(class, target, signature.params))
            .collect();
        // A class whose implementation it inherits from a superclass another unit laid out has
        // no arm of its own; the interface stub its table holds by the member's identity is the
        // only path that reaches it.
        if stub.is_none() && implementors.len() != declared.len() {
            return None;
        }
        let stub = match stub
            .map(|(identity, params)| self.interface_stub_number(identity, &signature, params))
            .transpose()
        {
            Ok(stub) => stub,
            Err(declined) => return Some(Err(declined)),
        };
        let runtime =
            match self.runtime_implementations(signature, self.checked_type(call.receiver), None) {
                Ok(runtime) => runtime,
                Err(declined) => return Some(Err(declined)),
            };
        let bridge = self
            .file
            .mapped_collection(Ty::obj_name(internal))
            .is_some_and(|collection| collection.has_special_bridge(signature.name));
        // A runtime collection is not one of the classes above. The member's own runtime function
        // is the remaining arm; an abstract-method trap would be a call the program did make.
        let runtime_arm = self.checked_type(call.receiver).and_then(|ty| {
            super::lists::collection_runtime_member(self.file, ty, signature, call.physical)
                .filter(|(_, carried, _)| carried.len() == call.args.len() + 1)
        });
        // The member's interface stub reaches every implementation record, this file's classes
        // included, so the call costs the same however many classes implement the interface. The
        // runtime's own objects are tried first, and any other goes through the stub. A member
        // Kotlin gives a special bridge, and `compareTo`, keep the arm of each class.
        let implementors = if stub.is_some()
            && !bridge
            && !super::super::super::intrinsics::is_comparable_compare_to(signature)
        {
            Vec::new()
        } else {
            implementors
        };
        Some(self.dependency_interface_dispatch(
            &implementors,
            &runtime,
            call,
            bridge,
            runtime_arm,
            stub.map(|(number, params)| (number, params, signature.ret)),
        ))
    }

    /// A member of a collection interface the runtime also realizes, called through an interface
    /// member the checker selected: see [`Self::collection_interface_call`]. `None` for any other
    /// member, and for a receiver whose static type is not an interface the runtime's collections
    /// stand behind.
    pub(super) fn collection_interface_member(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        call: InterfaceMemberCall<'_>,
        stub: Option<(Vec<u8>, &[Ty])>,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        stub.as_ref()?;
        let ty = self.checked_type(call.receiver)?;
        let internal = ty.non_null().obj_internal()?;
        super::lists::collection_runtime_member(self.file, ty, signature, call.physical)
            .filter(|(_, carried, _)| carried.len() == call.args.len() + 1)?;
        self.dependency_interface_member(internal, target, signature, call, stub)
    }

    /// A member of a library's abstract collection class, on a receiver the runtime's own
    /// collections stand behind: `ArrayList` has its `contains` from `AbstractCollection`.
    ///
    /// Where a class of the program extends the abstract class, that class has a table, and the
    /// runtime's collections do not carry it. Every object behind the receiver implements the
    /// interface member this one overrides, so the call is that member's. `None` where the class
    /// has no table or no runtime collection extends the receiver's class.
    pub(super) fn inherited_collection_member(
        &mut self,
        target: krusty::fir::ExternalCallableId,
        signature: super::super::super::intrinsics::FunctionSignature<'_>,
        member: &krusty::backend::BackendCallableFact,
        call: InterfaceMemberCall<'_>,
        params: &[Ty],
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let identity = self.runtime_collection_slot(member, call.receiver)?;
        self.collection_interface_member(target, signature, call, Some((identity.clone(), params)))
    }

    /// The same for a read of a property: `size` through an `AbstractMutableList`.
    pub(super) fn inherited_collection_property(
        &mut self,
        getter: &krusty::backend::BackendCallableFact,
        name: &str,
        receiver: u32,
        ret: Ty,
    ) -> Option<Result<Option<Value>, Unsupported>> {
        self.runtime_collection_slot(getter, receiver)?;
        self.list_property_member(name, receiver, ret)
    }

    /// The interface member that `member`, declared by a class with a table, overrides, where a
    /// collection the runtime makes may be the object behind `receiver`.
    fn runtime_collection_slot<'m>(
        &self,
        member: &'m krusty::backend::BackendCallableFact,
        receiver: u32,
    ) -> Option<&'m Vec<u8>> {
        let Some(krusty::types::SemanticCallableOwner::Classifier(owner)) =
            member.declaration_owner
        else {
            return None;
        };
        self.file.laid_out.get(owner)?;
        let class = self.checked_type(receiver)?.non_null().obj_internal()?;
        (!member.owner_is_interface
            && super::classifier_shapes::has_runtime_collections(self.file.classifiers, class))
        .then(|| member.overridden_interface_slots.first())
        .flatten()
    }

    /// Dispatch among the classes of this file implementing a dependency interface member, then
    /// among the classes the runtime makes that implement it.
    ///
    /// `bridge` is a collection special bridge: an argument that is not an instance of the
    /// override's element type answers the rejection (`false`, or `-1` for an index) instead of
    /// being cast into that element type.
    fn dependency_interface_dispatch(
        &mut self,
        implementors: &[ImplementorArm],
        runtime: &[RuntimeImplementation],
        call: InterfaceMemberCall<'_>,
        bridge: bool,
        runtime_arm: Option<(&'static str, Vec<Ty>, Ty)>,
        stub: Option<(u32, Vec<Ty>, Ty)>,
    ) -> Result<Option<Value>, Unsupported> {
        let object = self.reference(call.receiver)?;
        if self.terminated {
            return Ok(None);
        }
        let mut operands = Vec::with_capacity(call.args.len());
        for argument in call.args {
            let Some(operand) = self.handed_over(*argument)? else {
                return Ok(None);
            };
            operands.push(operand);
        }
        let runtime_operands = operands.clone();
        self.dispatch_by_implementor_with(
            implementors,
            object,
            &operands,
            call.ret,
            bridge,
            |body, object| {
                if let Some((symbol, carried, runtime_answer)) = &runtime_arm {
                    let (symbol, runtime_answer) = (*symbol, *runtime_answer);
                    let runtime = RuntimeEntry {
                        symbol,
                        carried,
                        answer: runtime_answer,
                    };
                    return match stub {
                        Some((number, params, declared_ret)) => body.collection_interface_call(
                            "kt_is_runtime_collection",
                            runtime,
                            InterfaceStub {
                                number,
                                params: &params,
                                ret: declared_ret,
                            },
                            object,
                            &runtime_operands,
                            call.ret,
                        ),
                        None => {
                            body.runtime_entry_call(runtime, object, &runtime_operands, call.ret)
                        }
                    };
                }
                body.dispatch_runtime_implementations(
                    runtime,
                    object,
                    &runtime_operands,
                    call.ret,
                    |body| {
                        let Some((number, params, declared_ret)) = stub.as_ref() else {
                            // No source class and no runtime function realizes this member.
                            body.runtime_call("kt_abstract_method_called", &[], Ty::Unit, &[])?;
                            return Ok(None);
                        };
                        body.dispatch_through_stub(
                            object,
                            *number,
                            &runtime_operands,
                            params,
                            *declared_ret,
                            call.ret,
                        )
                    },
                )
            },
        )
    }

    /// Call the runtime function that realizes a member, converting each operand to the
    /// carrier that function takes and the result to the type the call site asked for.
    fn runtime_entry_call(
        &mut self,
        runtime: RuntimeEntry<'_>,
        object: Value,
        operands: &[(Value, Option<Ty>)],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        let RuntimeEntry {
            symbol,
            carried,
            answer: runtime_answer,
        } = runtime;
        let sources: Vec<Option<Ty>> = operands.iter().map(|(_, source)| *source).collect();
        let scalar = super::lists::scalar_entry(symbol, carried, runtime_answer, &sources, ret);
        let (symbol, carried, runtime_answer) = match &scalar {
            Some((entry, entry_carried, entry_answer)) => {
                (*entry, entry_carried.as_slice(), *entry_answer)
            }
            None => (symbol, carried, runtime_answer),
        };
        let mut values = Vec::with_capacity(carried.len());
        values.push(object);
        for ((value, source), target) in operands.iter().zip(carried.iter().skip(1)) {
            let Some(converted) = self.convert(*value, *source, *target)? else {
                return Ok(None);
            };
            values.push(converted);
        }
        if symbol == "kt_iterable_iterator" && self.frame.iterator_site && values.len() == 1 {
            return self.frame_iterator_of(object, runtime_answer, ret);
        }
        let Some(produced) = self.runtime_call(symbol, carried, runtime_answer, &values)? else {
            return Ok(None);
        };
        self.convert(produced, Some(runtime_answer), ret)
    }

    /// A collection interface member the runtime also realizes, on an object that may be either
    /// the runtime's or the program's. Which one made it is a question of representation, asked
    /// of the object: a collection the runtime made answers through the runtime entry point, and
    /// any other through the interface member's stub, which the link joins to whatever class of
    /// whichever unit implements it, as every interface call is joined.
    pub(super) fn collection_interface_call(
        &mut self,
        made_by: &'static str,
        runtime: RuntimeEntry<'_>,
        stub: InterfaceStub<'_>,
        object: Value,
        operands: &[(Value, Option<Ty>)],
        ret: Ty,
    ) -> Result<Option<Value>, Unsupported> {
        self.null_check(object)?;
        let made = self
            .runtime_call(made_by, &[any()], Ty::Boolean, &[object])?
            .expect("a runtime receiver test returns a Boolean");
        let merge = self.builder.create_block();
        let carried = self.carrier(ret);
        if let Some(clif) = carried.clif() {
            self.builder.append_block_param(merge, clif);
        }
        let by_runtime = self.builder.create_block();
        let by_interface = self.builder.create_block();
        self.builder
            .ins()
            .brif(made, by_runtime, &[], by_interface, &[]);

        self.continue_in(by_runtime);
        self.builder.seal_block(by_runtime);
        let produced = self.runtime_entry_call(runtime, object, operands, ret)?;
        self.jump_to_merge(merge, carried, produced);

        self.continue_in(by_interface);
        self.builder.seal_block(by_interface);
        let produced =
            self.dispatch_through_stub(object, stub.number, operands, stub.params, stub.ret, ret)?;
        self.jump_to_merge(merge, carried, produced);

        self.builder.switch_to_block(merge);
        self.builder.seal_block(merge);
        Ok(carried.clif().map(|_| self.builder.block_params(merge)[0]))
    }

    /// A call of a member of a dependency CLASS the runtime also makes objects of
    /// (`IntIterator`, which an `IntArray`'s iterator stands behind). The program's own subclasses
    /// are instances of the class's descriptor and answer through its table; an object the runtime
    /// made is not, and answers through the runtime entry point the exact declaration binds. Which
    /// one this is, is asked of the descriptor address, as every type test is.
    ///
    /// `None` when the runtime has no entry point for the declaration, so the class dispatch is
    /// the only realization.
    pub(super) fn class_or_runtime_member(
        &mut self,
        class: ClassId,
        declaring: ClassId,
        fid: krusty::ir::FunId,
        receiver: u32,
        args: &[u32],
    ) -> Option<Result<Option<Value>, Unsupported>> {
        let ir = self.file.ir;
        let internal = ir.classes[class as usize].fq_name;
        let function = &ir.functions[fid as usize];
        let ty = self.checked_type(receiver)?;
        let owner = super::super::super::intrinsics::DeclarationOwner::classifier(internal);
        let signature = super::super::super::intrinsics::FunctionSignature::new(
            owner,
            &function.name,
            &function.params,
            function.ret,
        );
        let (symbol, carried, answer) = self.runtime_member_entry(internal, ty, signature)?;
        if carried.len() != args.len() + 1 {
            return None;
        }
        Some(self.class_or_runtime_call(
            (class, declaring),
            fid,
            receiver,
            args,
            (symbol, &carried, answer),
        ))
    }

    fn class_or_runtime_call(
        &mut self,
        (class, declaring): (ClassId, ClassId),
        fid: krusty::ir::FunId,
        receiver: u32,
        args: &[u32],
        runtime: (&'static str, &[Ty], Ty),
    ) -> Result<Option<Value>, Unsupported> {
        let params = super::super::super::captures::carried_parameters(self.file.ir, fid);
        let ret = self.file.ir.functions[fid as usize].ret;
        let Some(object) = self.receiver(receiver)? else {
            return Ok(None);
        };
        let arguments = self.arguments(args, &params)?;
        if self.terminated {
            return Ok(None);
        }
        let operands: Vec<(Value, Option<Ty>)> = arguments
            .iter()
            .zip(&params)
            .map(|(value, ty)| (*value, Some(parameter_slot(*ty))))
            .collect();
        let descriptor = self.file.classes[class as usize].descriptor;
        let (symbol, runtime_params, answer) = runtime;
        let entry = RuntimeEntry {
            symbol,
            carried: runtime_params,
            answer,
        };
        self.class_or_runtime_split(descriptor, object, &operands, ret, entry, |body, object| {
            if body.file.model.is_direct(fid) {
                let Some(id) = body.file.functions[fid as usize] else {
                    return Err(declined!(
                        "a direct call of the abstract method `{}`",
                        body.file.ir.functions[fid as usize].name
                    ));
                };
                let mut all = vec![object];
                all.extend_from_slice(&arguments);
                let func_ref = body.func_ref(id);
                let call = body.emit_call(func_ref, &all)?;
                return Ok(body.builder.inst_results(call).first().copied());
            }
            let key = super::super::super::classes::function_key(body.file.ir, declaring, fid);
            let Some(slot) = body.file.dispatch_of(class, &key) else {
                return Err(declined!(
                    "a method with no dispatch slot (`{}`)",
                    body.file.ir.functions[fid as usize].name
                ));
            };
            body.dispatch_through(object, slot, &params, ret, &arguments)
        })
    }

    /// One call on an object that is either an instance of the class `descriptor` stands for or
    /// an object the runtime made behind that type. A null object fails first, as table dispatch
    /// does. The descriptor address says which; the first
    /// answers through `class_path`, the second through the runtime entry point.
    pub(super) fn class_or_runtime_split(
        &mut self,
        descriptor: DataId,
        object: Value,
        operands: &[(Value, Option<Ty>)],
        ret: Ty,
        runtime: RuntimeEntry<'_>,
        class_path: impl FnOnce(&mut Self, Value) -> Result<Option<Value>, Unsupported>,
    ) -> Result<Option<Value>, Unsupported> {
        // `kt_is_instance` answers false for null, which would send it to the runtime entry
        // unchecked: a null receiver takes the null-receiver failure the table dispatch takes.
        self.null_check(object)?;
        let type_address = self.data_address(descriptor);
        let made_by_class = self
            .runtime_call(
                "kt_is_instance",
                &[any(), any()],
                Ty::Boolean,
                &[object, type_address],
            )?
            .expect("`kt_is_instance` returns a Boolean");
        let merge = self.builder.create_block();
        let carried = self.carrier(ret);
        if let Some(clif) = carried.clif() {
            self.builder.append_block_param(merge, clif);
        }
        let by_class = self.builder.create_block();
        let by_runtime = self.builder.create_block();
        self.builder
            .ins()
            .brif(made_by_class, by_class, &[], by_runtime, &[]);

        self.continue_in(by_class);
        self.builder.seal_block(by_class);
        let produced = class_path(self, object)?;
        self.jump_to_merge(merge, carried, produced);

        self.continue_in(by_runtime);
        self.builder.seal_block(by_runtime);
        let produced = self.runtime_entry_call(runtime, object, operands, ret)?;
        self.jump_to_merge(merge, carried, produced);

        self.builder.switch_to_block(merge);
        self.builder.seal_block(merge);
        Ok(carried.clif().map(|_| self.builder.block_params(merge)[0]))
    }

    pub(super) fn dispatch_by_implementor_with(
        &mut self,
        implementors: &[ImplementorArm],
        object: Value,
        arguments: &[(Value, Option<Ty>)],
        answer: Ty,
        bridge: bool,
        runtime: impl FnOnce(&mut Self, Value) -> Result<Option<Value>, Unsupported>,
    ) -> Result<Option<Value>, Unsupported> {
        let merge = self.builder.create_block();
        let carried = self.carrier(answer);
        if let Some(clif) = carried.clif() {
            self.builder.append_block_param(merge, clif);
        }
        for arm in implementors {
            let matches = self.is_instance_of_class(object, arm.descriptor, arm.exact)?;
            let mine = self.builder.create_block();
            let rest = self.builder.create_block();
            self.builder.ins().brif(matches, mine, &[], rest, &[]);

            self.continue_in(mine);
            self.builder.seal_block(mine);
            if bridge
                && self.bridge_argument_misses(arguments, &arm.params, answer, merge, carried)?
            {
                self.continue_in(rest);
                self.builder.seal_block(rest);
                continue;
            }
            let mut operands = Vec::with_capacity(arguments.len());
            for (&(value, source), boundary) in arguments.iter().zip(&arm.params) {
                // A `Unit` parameter is passed as the `Unit` instance, in a reference slot.
                let declared = parameter_slot(boundary.declared);
                let Some(crossing) = self.convert(value, source, declared)? else {
                    return Ok(None);
                };
                let Some(converted) = self.convert(
                    crossing,
                    Some(declared),
                    parameter_slot(boundary.implementation),
                )?
                else {
                    return Ok(None);
                };
                operands.push(converted);
            }
            let params: Vec<Ty> = arm
                .params
                .iter()
                .map(|p| parameter_slot(p.implementation))
                .collect();
            let produced = self.dispatch(object, arm.slot, &params, arm.ret, &operands)?;
            let produced = match produced {
                Some(value) if arm.ret == answer => Some(value),
                Some(value) if arm.ret == arm.declared_ret || arm.declared_ret == answer => {
                    self.convert(value, Some(arm.ret), answer)?
                }
                Some(value) => match self.convert(value, Some(arm.ret), arm.declared_ret)? {
                    Some(crossing) => self.convert(crossing, Some(arm.declared_ret), answer)?,
                    None => self.unit_where_wanted(answer)?,
                },
                None => self.unit_where_wanted(answer)?,
            };
            self.jump_to_merge(merge, carried, produced);
            self.continue_in(rest);
            self.builder.seal_block(rest);
        }
        let produced = runtime(self, object)?;
        self.jump_to_merge(merge, carried, produced);

        self.builder.switch_to_block(merge);
        self.builder.seal_block(merge);
        Ok(carried.clif().map(|_| self.builder.block_params(merge)[0]))
    }

    /// An argument of a collection special bridge that is not an instance of the override's
    /// element. The rejection is already on its way to `merge`; the caller continues with the
    /// next implementor.
    fn bridge_argument_misses(
        &mut self,
        arguments: &[(Value, Option<Ty>)],
        params: &[ParameterBoundary],
        answer: Ty,
        merge: Block,
        carried: Carrier,
    ) -> Result<bool, Unsupported> {
        let (Some((value, source)), Some(boundary)) = (arguments.first(), params.first()) else {
            return Ok(false);
        };
        let BridgeArgumentCheck::SpecialReject {
            tested,
            rejects_null,
        } = boundary.check
        else {
            return Ok(false);
        };
        if source.is_some_and(|ty| {
            tested.is_none_or(|want| ty.non_null() == want.non_null())
                && (!rejects_null || !ty.is_nullable())
        }) {
            return Ok(false);
        }
        let Some(boxed) = self.convert(*value, *source, any())? else {
            return Ok(false);
        };
        let Some((accepted, rejected)) = self.bridge_argument_guard(boxed, tested, rejects_null)?
        else {
            return Ok(false);
        };
        self.continue_in(rejected);
        self.builder.seal_block(rejected);
        let rejected_value = self.bridge_rejection(answer);
        self.jump_to_merge(merge, carried, rejected_value);
        self.continue_in(accepted);
        self.builder.seal_block(accepted);
        Ok(false)
    }

    /// Emit the branch of a collection special bridge on one erased reference argument: go to the
    /// first block when the argument is an instance of `tested` (and `null` unless
    /// `rejects_null`), and to the second, which the caller fills with the bridge's rejection,
    /// when it is not. `None` when nothing remains to guard.
    pub(super) fn bridge_argument_guard(
        &mut self,
        value: Value,
        tested: Option<Ty>,
        rejects_null: bool,
    ) -> Result<Option<(Block, Block)>, Unsupported> {
        if tested.is_some_and(|ty| ty.non_null() == Ty::Nothing) {
            let accepted = self.builder.create_block();
            let rejected = self.builder.create_block();
            if rejects_null {
                // Non-null `Nothing` has no runtime instance, so every call misses the guard.
                self.builder.ins().jump(rejected, &[]);
            } else {
                // `Nothing?` admits only `null`.
                let absent = self.builder.ins().icmp_imm_u(IntCC::Equal, value, 0);
                self.builder
                    .ins()
                    .brif(absent, accepted, &[], rejected, &[]);
            }
            return Ok(Some((accepted, rejected)));
        }
        let descriptor = match tested {
            Some(ty) => self.file.type_descriptor(ty)?,
            None => None,
        };
        let Some(descriptor) = descriptor else {
            if !rejects_null {
                return Ok(None);
            }
            let absent = self.builder.ins().icmp_imm_u(IntCC::Equal, value, 0);
            let accepted = self.builder.create_block();
            let rejected = self.builder.create_block();
            self.builder
                .ins()
                .brif(absent, rejected, &[], accepted, &[]);
            return Ok(Some((accepted, rejected)));
        };
        let type_address = self.data_address(descriptor);
        let mut matches = self
            .runtime_call(
                "kt_is_instance",
                &[any(), any()],
                Ty::Boolean,
                &[value, type_address],
            )?
            .expect("`kt_is_instance` returns a Boolean");
        if !rejects_null {
            let absent = self.builder.ins().icmp_imm_u(IntCC::Equal, value, 0);
            matches = self.builder.ins().bor(matches, absent);
        }
        let accepted = self.builder.create_block();
        let rejected = self.builder.create_block();
        self.builder
            .ins()
            .brif(matches, accepted, &[], rejected, &[]);
        Ok(Some((accepted, rejected)))
    }

    /// `contains`/`remove` answer `false` for a foreign argument; an index answers `-1`.
    pub(super) fn bridge_rejection(&mut self, answer: Ty) -> Option<Value> {
        let clif = self.carrier(answer).clif()?;
        let bits = if answer == Ty::Int { -1 } else { 0 };
        Some(self.builder.ins().iconst(clif, bits))
    }

    fn unit_where_wanted(&mut self, answer: Ty) -> Result<Option<Value>, Unsupported> {
        if self.terminated || self.carrier(answer) != Carrier::Ref {
            return Ok(None);
        }
        self.runtime_call("kt_unit", &[], any(), &[])
    }

    fn jump_to_merge(&mut self, merge: Block, carried: Carrier, produced: Option<Value>) {
        if self.terminated {
            return;
        }
        match (carried.clif(), produced) {
            (Some(_), Some(value)) => {
                self.builder.ins().jump(merge, &[BlockArg::Value(value)]);
            }
            (Some(clif), None) => {
                let filler = match clif {
                    types::F32 => self.builder.ins().f32const(0.0),
                    types::F64 => self.builder.ins().f64const(0.0),
                    integer => self.builder.ins().iconst(integer, 0),
                };
                self.builder.ins().jump(merge, &[BlockArg::Value(filler)]);
            }
            (None, _) => {
                self.builder.ins().jump(merge, &[]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use krusty::compilation_target::CompilationTarget;
    use krusty::diag::DiagSink;
    use krusty::features::{LangFeatures, Session};
    use krusty::frontend::{analyze_source_set_streaming, PlatformProvider, SourceInput};
    use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
    use krusty::kotlin_version::KotlinVersion;
    use krusty::language_version::LanguageVersion;

    fn assert_compiles_for_native(source: &str) {
        assert_sources_compile_for_native(&[("Sample", source)]);
    }

    fn assert_sources_compile_for_native(sources: &[(&str, &str)]) {
        let target = crate::NativeTarget::new(crate::Arch::Aarch64, crate::Os::Linux);
        let stdlib = krusty::toolchain::kotlin_stdlib_klib_or_reason(CompilationTarget::Native)
            .unwrap_or_else(|reason| panic!("Native stdlib must be provisioned: {reason}"));
        let libraries = KlibLibraries::open(&[KlibLibraryInput::platform_stdlib(
            stdlib,
            KlibStdlibSemantics::Native,
        )])
        .expect("open Native stdlib");
        let lang = LanguageVersion::default_for(KotlinVersion::V2_5_0);
        let features = LangFeatures::for_release(KotlinVersion::V2_5_0, lang, lang);
        let inputs: Vec<_> = sources
            .iter()
            .map(|&(stem, source)| SourceInput::kotlin(source).with_file_stem(stem))
            .collect();
        let platform = PlatformProvider::new(CompilationTarget::Native, Box::new(libraries));
        let mut diags = DiagSink::new();
        let analysis = analyze_source_set_streaming(
            &inputs,
            platform,
            &Session::new(features, "sample"),
            &mut diags,
        );
        assert_eq!(diags.diags.len(), 0, "{:?}", diags.diags);
        let stems: Vec<_> = sources
            .iter()
            .map(|(stem, _)| (*stem).to_string())
            .collect();
        let backend = crate::CraneliftBackend::new(target)
            .with_entry(crate::Entry::Main)
            .verified();
        let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
        assert_eq!(diags.diags.len(), 0, "{:?}", diags.diags);
        assert!(artifacts.iter().any(|(name, _)| name.ends_with(".o")));
    }

    #[test]
    fn renamed_special_function_bridges_fixture_compiles_for_native() {
        let source =
            include_str!("../../../../../tests/box_regressions/renamedSpecialFunctionBridges.kt")
                .replace("OPTIONAL_JVM_INLINE_ANNOTATION\n", "");
        assert_compiles_for_native(&source);
    }

    #[test]
    fn cross_file_delegated_forwarders_compile_for_native() {
        assert_sources_compile_for_native(&[
            (
                "Defs",
                r#"
                    interface A {
                        var x: String
                    }
                    open class B : A {
                        override lateinit var x: String
                    }
                    interface C : A
                    open class D : C {
                        override var x: String
                            get() = "OK"
                            set(_) {}
                    }
                    class E : B(), C by D()
                "#,
            ),
            (
                "Main",
                r#"
                    fun main() {
                        val e = E()
                        e.x = "Fail"
                        val b: B = e
                        println(e.x + b.x)
                    }
                "#,
            ),
        ]);
        assert_sources_compile_for_native(&[
            (
                "Defs",
                r#"
                    value class Wrap(val v: Int)
                    interface Ops {
                        fun op(x: Wrap): Wrap
                    }
                    class Impl : Ops {
                        override fun op(x: Wrap) = Wrap(x.v + 1)
                    }
                    open class Base(d: Ops) : Ops by d
                    class Holder {
                        companion object : Ops by Impl()
                    }
                "#,
            ),
            (
                "Main",
                r#"
                    fun main() {
                        val b = Base(Impl())
                        println(b.op(Wrap(1)).v + Holder.op(Wrap(2)).v)
                    }
                "#,
            ),
        ]);
    }

    #[test]
    fn cross_file_suspend_delegated_forwarder_subclass_overrides_compile_for_native() {
        let source = include_str!(
            "../../../../../tests/box_regressions/aSuspendMemberDelegatedInAnotherFile.kt"
        );
        let (parents, main) = source
            .split_once("// FILE: main.kt\n")
            .expect("fixture defines parents.kt and main.kt");
        assert_sources_compile_for_native(&[("parents", parents), ("main", main)]);
    }
}
