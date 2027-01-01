//! What a type descriptor tells the link about the interfaces it implements: one record per
//! implemented member number of its module's interfaces, holding the number, the type and the
//! function at that number of the type's interface table; one record per implemented member of a
//! dependency's interfaces, by the member's KLIB identity; and, per file, the identity of every
//! member its interfaces declare (see `native::interface_calls`).

use super::super::super::interface_calls::{
    function_implementations_section, identities_section, implementations_section, padded,
    DEPENDENCY_IMPLEMENTATIONS_SECTION, RECORD_SIZE,
};
use super::*;
use krusty::backend::class_tables::module_slots::PlanKey;
use krusty::backend::interface_identity::{member_identity, property_member_identity};
use krusty::fir::ResolvedFunctionOverrideTarget;

use super::super::super::laid_out_classes::{BridgeEntry, DependencyImplementation};
use krusty::ir::function_bridge_parameters::BridgeArgumentCheck;

#[cfg(test)]
mod property_identity_tests;

/// One member of a dependency's interface a converted lambda implements, as the checker froze it.
pub(super) struct SamDependencyMember {
    pub(super) identity: Vec<u8>,
    pub(super) parameters: Vec<Ty>,
    pub(super) result: Ty,
}

impl FileLowering<'_> {
    /// Record, for the link, which function stands at each number of `itable`, the interface
    /// table of the type `descriptor` describes: see `native::interface_calls`. A number the type
    /// does not implement holds the abstract-member trap only to keep the table dense, and is left
    /// out.
    pub(super) fn record_interface_implementations(
        &mut self,
        descriptor: DataId,
        base: &str,
        itable: &[FuncId],
    ) -> Result<(), Unsupported> {
        if itable.is_empty() {
            return Ok(());
        }
        let abstract_member = self.import("kt_abstract_method_called", &[], Ty::Unit)?;
        let implemented = itable
            .iter()
            .enumerate()
            .filter(|(_, function)| **function != abstract_member)
            .map(|(number, function)| (number as u32, *function))
            .collect::<Vec<_>>();
        if implemented.is_empty() {
            return Ok(());
        }
        let section = implementations_section(self.module_name);
        self.define_implementation_records(
            &format!("kt_itfimpl_{base}"),
            &section,
            descriptor,
            &implemented,
        )
    }

    /// Record, for the link, which function answers a call through a function type of each operand
    /// count `type` implements (`native::interface_calls`, the function protocol).
    pub(super) fn record_function_implementations(
        &mut self,
        descriptor: DataId,
        base: &str,
        functions: &[(usize, FuncId)],
    ) -> Result<(), Unsupported> {
        if functions.is_empty() {
            return Ok(());
        }
        let implemented = functions
            .iter()
            .map(|&(operands, function)| (operands as u32, function))
            .collect::<Vec<_>>();
        self.define_implementation_records(
            &format!("kt_fnimpl_{base}"),
            &function_implementations_section(),
            descriptor,
            &implemented,
        )
    }

    fn define_implementation_records(
        &mut self,
        symbol: &str,
        section: &str,
        descriptor: DataId,
        implemented: &[(u32, FuncId)],
    ) -> Result<(), Unsupported> {
        let id = self.declare_local_data(symbol, false)?;
        let mut description = DataDescription::new();
        let mut contents = vec![0; implemented.len() * RECORD_SIZE as usize];
        for (record, &(number, _)) in contents
            .as_chunks_mut::<{ RECORD_SIZE as usize }>()
            .0
            .iter_mut()
            .zip(implemented)
        {
            record[..8].copy_from_slice(&u64::from(number).to_le_bytes());
        }
        description.define(contents.into_boxed_slice());
        description.set_align(8);
        description.set_custom_section(section);
        let ty = self
            .module
            .declare_data_in_data(descriptor, &mut description);
        for (index, &(_, function)) in implemented.iter().enumerate() {
            let at = (index as u64 * RECORD_SIZE) as u32;
            description.write_data_addr(at + 8, ty, 0);
            let function = self.module.declare_func_in_data(function, &mut description);
            description.write_function_addr(at + 16, function);
        }
        self.module
            .define_data(id, &description)
            .map_err(|error| format!("defining `{symbol}` ({error})"))?;
        Ok(())
    }
}

impl FileLowering<'_> {
    /// The stub number of one dependency interface member this file calls, by the member's
    /// interface identity (`krusty::backend::interface_identity`). The same member keeps one
    /// number, after the numbers of this module's own interfaces.
    pub(super) fn dependency_interface_number(&mut self, bytes: Vec<u8>) -> u32 {
        let count = self.model.numbers().count();
        let numbers = &mut *self.dependency_interface_numbers;
        let number = match numbers.dependency.get(&bytes).copied() {
            Some(number) => number,
            None => {
                // Fresh across the module: no installed member of any file and no other
                // dependency member has it.
                let number = numbers.extended.fresh(count);
                numbers.dependency.insert(bytes.clone(), number);
                number
            }
        };
        if !self
            .dependency_interface_calls
            .iter()
            .any(|(known, _)| *known == number)
        {
            self.dependency_interface_calls.push((number, bytes));
        }
        number
    }

    /// Name, for the link, the KLIB identity of every function an interface of this file
    /// declares, beside its member number: what a dependent module's class implementing the member
    /// records its implementation under (see `native::interface_calls`); likewise every getter
    /// and setter of a property an interface of this file declares.
    pub(super) fn define_interface_identities(&mut self) -> Result<(), Unsupported> {
        let numbers = self.slot_plan.interfaces();
        let mut entries = self
            .ir
            .checked_callable_functions
            .iter()
            .filter_map(|(callable, function)| {
                let identity = self.dependency_signatures.interface_member(*function)?;
                let number = numbers.number(PlanKey::Callable(*callable))?;
                Some((number, member_identity(identity)))
            })
            .chain(
                self.ir
                    .local_property_layouts
                    .keys()
                    .filter_map(|property| {
                        Some((
                            *property,
                            self.dependency_signatures.interface_property(*property)?,
                        ))
                    })
                    .flat_map(|(property, getter)| {
                        [
                            (PlanKey::Getter(property), false),
                            (PlanKey::Setter(property), true),
                        ]
                        .into_iter()
                        .filter_map(move |(key, setter)| {
                            Some((
                                numbers.number(key)?,
                                property_member_identity(getter, setter)?,
                            ))
                        })
                    }),
            )
            .collect::<Vec<_>>();
        entries.extend(
            self.dependency_interface_calls
                .iter()
                .map(|(number, identity)| (*number, identity.clone())),
        );
        if entries.is_empty() {
            return Ok(());
        }
        entries.sort_unstable();
        entries.dedup();
        let mut contents = Vec::new();
        for (number, identity) in &entries {
            contents.extend_from_slice(&u64::from(*number).to_le_bytes());
            contents.extend_from_slice(&(identity.len() as u64).to_le_bytes());
            push_padded(&mut contents, identity);
        }
        let id = self.declare_local_data("kt_itfids", false)?;
        let mut description = DataDescription::new();
        description.define(contents.into_boxed_slice());
        description.set_align(8);
        description.set_custom_section(&identities_section(self.module_name));
        self.module
            .define_data(id, &description)
            .map_err(|error| format!("defining `kt_itfids` ({error})"))?;
        Ok(())
    }

    /// Record, for the link, the function each member of a DEPENDENCY's interface stands at for
    /// the type `descriptor` describes, an instance of `class`, by the member's KLIB identity:
    /// the dependency's calls through the member reach this type only through these records.
    /// `tables` are the class's own virtual and interface tables: an override of a dependency
    /// member takes a slot of its own, so the most derived implementation is read there, and a
    /// default of this module's interface stands at that interface member's number.
    pub(super) fn record_dependency_implementations(
        &mut self,
        descriptor: DataId,
        base: &str,
        class: ClassId,
        tables: (&[FuncId], &[FuncId]),
    ) -> Result<Vec<(Vec<u8>, FuncId)>, Unsupported> {
        let (vtable, itable) = tables;
        let mut implemented: Vec<(Vec<u8>, FuncId)> = Vec::new();
        for (identity, implementation) in self.dependency_implementations(class)? {
            let function = match implementation {
                DependencyImplementation::Slot(slot) => vtable.get(slot as usize).copied(),
                DependencyImplementation::Interface(number) => itable.get(number as usize).copied(),
                DependencyImplementation::Function(function) => {
                    Some(self.import_object_function(&function)?)
                }
                DependencyImplementation::Declared(function) => Some(function),
                DependencyImplementation::Bridge {
                    target,
                    declared,
                    implemented,
                    checks,
                } => {
                    let function =
                        self.dependency_bridge(class, target, &declared, &implemented, &checks)?;
                    if self.exported.contains(&class) {
                        self.published_dependency_bridges
                            .insert((class, identity.clone()), self.object_function(function));
                    }
                    Some(function)
                }
            }
            .ok_or_else(|| {
                declined!(
                    "an implementation of a dependency's interface member outside the tables of \
                     `{}`",
                    self.kotlin_name(class)
                )
            })?;
            implemented.push((identity, function));
        }
        self.write_dependency_implementations(descriptor, base, &implemented)?;
        Ok(implemented)
    }

    /// Write, for the link, the record naming the function `descriptor`'s type implements each
    /// member of a dependency's interface with, by the member's KLIB identity.
    pub(super) fn write_dependency_implementations(
        &mut self,
        descriptor: DataId,
        base: &str,
        implemented: &[(Vec<u8>, FuncId)],
    ) -> Result<(), Unsupported> {
        if implemented.is_empty() {
            return Ok(());
        }
        let id = self.declare_local_data(&format!("kt_itfdep_{base}"), false)?;
        let mut description = DataDescription::new();
        let mut contents = Vec::new();
        let mut fields = Vec::with_capacity(implemented.len());
        for (identity, function) in implemented {
            let at = contents.len() as u32;
            contents.extend_from_slice(&(identity.len() as u64).to_le_bytes());
            contents.extend_from_slice(&[0; 16]);
            push_padded(&mut contents, identity);
            fields.push((at, *function));
        }
        description.define(contents.into_boxed_slice());
        description.set_align(8);
        description.set_custom_section(DEPENDENCY_IMPLEMENTATIONS_SECTION);
        let ty = self
            .module
            .declare_data_in_data(descriptor, &mut description);
        for (at, function) in fields {
            description.write_data_addr(at + 8, ty, 0);
            let function = self.module.declare_func_in_data(function, &mut description);
            description.write_function_addr(at + 16, function);
        }
        self.module
            .define_data(id, &description)
            .map_err(|error| format!("defining `kt_itfdep_{base}` ({error})"))?;
        Ok(())
    }

    /// Each member of a dependency's interface the `fun interface` `target`'s abstract member
    /// overrides, by the member's KLIB identity, with the member's declared parameters and
    /// result: what the object a lambda becomes when converted to `target` implements. A call
    /// through the dependency's member reaches that object through the link's record, not through
    /// this module's number, and hands over the overridden declaration's own operands.
    pub(super) fn sam_dependency_members(
        &self,
        target: &krusty::ir::IrSamTarget,
    ) -> Result<Vec<SamDependencyMember>, Unsupported> {
        let mut members: Vec<SamDependencyMember> = Vec::new();
        let method = match target.method_target {
            krusty::ir::IrSamMethod::Module(method) => method,
            // A dependency's own `fun interface`: every declaration of the method's override
            // family the checker froze is a dependency member.
            krusty::ir::IrSamMethod::External(_) => {
                for frame in &target.dispatch_methods {
                    let Some(krusty::ir::IrSamMethod::External(method)) = frame.method else {
                        continue;
                    };
                    let Some(identity) = self
                        .callables
                        .sam_declaration(method)
                        .and_then(|fact| fact.member_slot_identity())
                    else {
                        return Err(declined!(
                            "a dependency's functional interface member without its KLIB identity (`{}`)",
                            target.classifier.render()
                        ));
                    };
                    if !members.iter().any(|known| known.identity == identity) {
                        // A suspend member's carriers end with its continuation, which the
                        // checked frame's own parameters leave out.
                        let (parameters, result) =
                            krusty::backend::class_tables::module_slots::carried(
                                &frame.parameters,
                                frame.result,
                                target.suspend,
                            );
                        members.push(SamDependencyMember {
                            identity,
                            parameters: parameters.into_vec(),
                            result,
                        });
                    }
                }
                return Ok(members);
            }
            krusty::ir::IrSamMethod::FunctionTypeInvoke => return Ok(members),
        };
        for edge in self
            .ir
            .function_overrides
            .get(&target.classifier)
            .into_iter()
            .flatten()
        {
            let ResolvedFunctionOverrideTarget::External(overridden) = edge.overridden else {
                continue;
            };
            if !edge.overridden_is_interface
                || edge.implementation != ResolvedFunctionOverrideTarget::Module(method)
            {
                continue;
            }
            let Some(identity) = self
                .callables
                .callable(overridden)
                .and_then(|fact| fact.dependency_callable.as_ref())
            else {
                continue;
            };
            let identity = member_identity(identity);
            if members.iter().any(|known| known.identity == identity) {
                continue;
            }
            members.push(SamDependencyMember {
                identity,
                parameters: edge.declared_parameters.clone(),
                result: edge.declared_result,
            });
        }
        Ok(members)
    }

    /// The bridges of a class no instance of which is made here, which a class of another module
    /// extending it inherits: published like those of an instantiable class, with no record of
    /// their own since the class has no type to record them for.
    pub(super) fn publish_dependency_bridges(&mut self, class: ClassId) -> Result<(), Unsupported> {
        for (identity, implementation) in self.dependency_implementations(class)? {
            if let DependencyImplementation::Bridge {
                target,
                declared,
                implemented,
                checks,
            } = implementation
            {
                let function =
                    self.dependency_bridge(class, target, &declared, &implemented, &checks)?;
                self.published_dependency_bridges
                    .insert((class, identity), self.object_function(function));
            }
        }
        Ok(())
    }

    /// A bridge standing for the member a dependency's interface declares as `declared`, which
    /// the override at `slot` implements as `implemented`; see
    /// [`DependencyImplementation::Bridge`].
    fn dependency_bridge(
        &mut self,
        class: ClassId,
        target: BridgeEntry,
        declared: &(Vec<Ty>, Ty),
        implemented: &(Vec<Ty>, Ty),
        checks: &[BridgeArgumentCheck],
    ) -> Result<FuncId, Unsupported> {
        let mut params = vec![any()];
        params.extend(declared.0.iter().copied());
        let name = format!(
            "kt_{}__dependency_bridge_{}",
            self.class_base(class),
            self.dependency_bridges
        );
        self.dependency_bridges += 1;
        let id = self.declare_class_function(class, &name, &params, declared.1)?;
        self.define_converting_bridge(
            (&declared.0, declared.1),
            (&implemented.0, implemented.1),
            match target {
                BridgeEntry::Slot(slot) => super::object_entries::BridgeTarget::Slot(slot),
                BridgeEntry::Function(function) => {
                    super::object_entries::BridgeTarget::Function(function)
                }
                BridgeEntry::Interface(number) => {
                    super::object_entries::BridgeTarget::Interface(number)
                }
            },
            checks,
            &format!("bridge of `{}`", self.kotlin_name(class)),
            id,
        )?;
        Ok(id)
    }

    /// The function that implements the dependency interface default `declaration` for `owner`,
    /// recorded at `identity`, when its body is exported to this module. A default whose body
    /// lowering does not model is not supported: a call through the member declines instead of
    /// reaching nothing.
    fn inherited_default_function(
        &mut self,
        owner: ClassId,
        identity: &[u8],
        declaration: krusty::fir::ExternalCallableId,
        source_modules: &krusty::fx_hash::HashSet<&str>,
    ) -> Result<Option<DependencyImplementation>, Unsupported> {
        let Some(member) = self
            .callables
            .callable(declaration)
            .and_then(|fact| fact.dependency_callable.as_ref())
            .filter(|member| source_modules.contains(member.module.as_str()))
        else {
            return Ok(None);
        };
        let Some(export) = self.dependency_symbols.get(member) else {
            self.unimplementable_interface_members.insert(
                identity.to_vec(),
                format!(
                    "a default a dependency's interface declares without a body to call (`{}`)",
                    self.kotlin_name(owner)
                ),
            );
            return Ok(None);
        };
        let (symbol, parameters, result) = (
            export.symbol.clone(),
            export.signature.parameters().to_vec(),
            export.signature.result(),
        );
        let function = self.import(&symbol, &parameters, result)?;
        Ok(Some(DependencyImplementation::Function(
            self.object_function(function),
        )))
    }

    /// The identity of the interface declaration `default` that a class inherits without
    /// overriding, when a call through that interface names it instead of the member it
    /// overrides (`identity`) and `implemented` does not answer it yet.
    fn default_declaration_identity(
        &self,
        default: krusty::fir::ExternalCallableId,
        identity: &[u8],
        implemented: &[(Vec<u8>, DependencyImplementation)],
    ) -> Option<Vec<u8>> {
        self.callables
            .callable(default)
            .and_then(|fact| fact.dependency_callable.as_ref())
            .map(member_identity)
            .filter(|declared| {
                declared.as_slice() != identity
                    && !implemented.iter().any(|(known, _)| known == declared)
            })
    }

    /// Whether `class` or a superclass of it in this file inherits the dependency interface's
    /// default `declaration`: the class whose supertypes name the interface records it, and the
    /// classes below it in an abstract chain answer through its record.
    fn inherits_default_from(
        &self,
        class: ClassId,
        declaration: krusty::fir::ExternalCallableId,
    ) -> bool {
        let mut current = Some(class);
        while let Some(owner) = current {
            let name = self.ir.classes[owner as usize].fq_name_id();
            if self.inherits_default(name, declaration) {
                return true;
            }
            current = self.model.layout(owner).superclass;
        }
        false
    }

    /// Whether the class named `class` inherits the dependency interface default `declaration`
    /// without overriding it.
    fn inherits_default(
        &self,
        class: krusty::types::TypeName,
        declaration: krusty::fir::ExternalCallableId,
    ) -> bool {
        self.ir
            .inherited_defaults
            .get(&class)
            .into_iter()
            .flatten()
            .any(|default| {
                default.body
                    == krusty::fir::InheritedDefaultBody::DependencyInterfaceMethod(declaration)
            })
    }

    /// How an instance of `class` implements each member of another source module's interface,
    /// by the member's KLIB identity, most derived first: by the function at a slot of its vtable
    /// (an override takes a slot of its own, so the most derived implementation is read there),
    /// at a number of its interface table (a default of this module's interface), or by a
    /// dependency's default. Past its superclasses in this file, a superclass an earlier file laid
    /// out answers from its record.
    pub(super) fn dependency_implementations(
        &mut self,
        class: ClassId,
    ) -> Result<Vec<(Vec<u8>, DependencyImplementation)>, Unsupported> {
        let mut implemented: Vec<(Vec<u8>, DependencyImplementation)> = Vec::new();
        // Executable exports are needed only for inherited default bodies below. Abstract
        // interface declarations still own dispatch identities even when their KLIB has no body
        // exports: implementations must publish the recorded declared-to-implementation frame.
        let source_modules: krusty::fx_hash::HashSet<&str> = self
            .dependency_symbols
            .keys()
            .map(|member| member.module.as_str())
            .collect();
        let mut root = class;
        while let Some(parent) = self.model.layout(root).superclass {
            root = parent;
        }
        let inherits_record = self.laid_out_superclass(root).is_some();
        let mut current = Some(class);
        while let Some(owner) = current {
            let name = self.ir.classes[owner as usize].fq_name_id();
            for edge in self.ir.function_overrides.get(&name).into_iter().flatten() {
                let ResolvedFunctionOverrideTarget::External(target) = edge.overridden else {
                    continue;
                };
                if !edge.overridden_is_interface {
                    continue;
                }
                // A serialized accessor a materialized class declares as a method keeps the
                // identity of its property's getter or setter: the one a read or write of the
                // interface property names its stub by.
                let Some(identity) = self
                    .callables
                    .callable(target)
                    .and_then(|fact| fact.member_slot_identity())
                else {
                    continue;
                };
                if implemented.iter().any(|(known, _)| *known == identity) {
                    continue;
                }
                // A default an interface publishes and the class does not override implements the
                // member with its own body, which is not a slot of the class: the member's own
                // default, or one a subinterface overrides it with.
                let interface_default = match edge.implementation {
                    ResolvedFunctionOverrideTarget::External(implementation) => self
                        .callables
                        .callable(implementation)
                        .is_some_and(|fact| fact.owner_is_interface),
                    ResolvedFunctionOverrideTarget::Module(_) => false,
                };
                if interface_default
                    && edge.implementation_function.is_some_and(|function| {
                        self.ir.functions[function as usize].dispatch_receiver
                            != Some(self.ir.classes[owner as usize].fq_name_id())
                    })
                {
                    let function = edge
                        .implementation_function
                        .and_then(|function| self.functions.get(function as usize).copied())
                        .flatten()
                        .ok_or_else(|| {
                            declined!(
                                "a default a dependency's interface declares without a body to \
                                 call (`{}.{}`)",
                                self.kotlin_name(owner),
                                edge.name
                            )
                        })?;
                    if let ResolvedFunctionOverrideTarget::External(default) = edge.implementation {
                        if let Some(declared) =
                            self.default_declaration_identity(default, &identity, &implemented)
                        {
                            implemented
                                .push((declared, DependencyImplementation::Declared(function)));
                        }
                    }
                    implemented.push((identity, DependencyImplementation::Declared(function)));
                    continue;
                }
                let representation_alike = edge.declared_parameters.len()
                    == edge.implementation_parameters.len()
                    && edge
                        .declared_parameters
                        .iter()
                        .zip(&edge.implementation_parameters)
                        .chain([(&edge.declared_result, &edge.implementation_result)])
                        .all(|(declared, implementation)| {
                            model::representation(self.values, *declared)
                                == model::representation(self.values, *implementation)
                        });
                let implementation = match edge.implementation {
                    ResolvedFunctionOverrideTarget::Module(callable) => Some(callable),
                    // A dependency interface's default the class inherits: the member implemented
                    // by the default stands at the identity of each interface member it
                    // overrides (`ContinuationInterceptor.get` for `Element.get`), as the
                    // default's own record does below.
                    ResolvedFunctionOverrideTarget::External(implementation)
                        if edge.implementation_function.is_none()
                            && (self.inherits_default_from(owner, implementation)
                                || self
                                    .callables
                                    .callable(implementation)
                                    .is_some_and(|fact| fact.owner_is_interface)) =>
                    {
                        if let Some(function) = self.inherited_default_function(
                            owner,
                            &identity,
                            implementation,
                            &source_modules,
                        )? {
                            // A call through the interface that declares the default names that
                            // declaration, not the member it overrides: the class answers both.
                            if let Some(declared) = self.default_declaration_identity(
                                implementation,
                                &identity,
                                &implemented,
                            ) {
                                implemented.push((declared, function.clone()));
                            }
                            implemented.push((identity, function));
                        }
                        continue;
                    }
                    // A dependency class's member a class here inherits: the record of the
                    // superclass an earlier file laid out answers it below.
                    ResolvedFunctionOverrideTarget::External(_)
                        if edge.implementation_function.is_none() && inherits_record =>
                    {
                        continue;
                    }
                    ResolvedFunctionOverrideTarget::External(_) => None,
                };
                // An interface of this module implementing the member stands at its own number
                // of the type's interface table unless a special collection bridge needs to guard
                // narrowed parameters before calling it; a class's implementation stands at its slot.
                let implementation_function = edge.implementation_function.or_else(|| {
                    implementation.and_then(|callable| {
                        self.ir.checked_callable_functions.get(&callable).copied()
                    })
                });
                let checks =
                    self.ir
                        .override_bridge_checks(self.classifiers, edge, implementation_function);
                let needs_special_guard =
                    edge.declared_parameters
                        .iter()
                        .zip(&checks)
                        .any(|(&declared, check)| {
                            self.carrier(declared) == Carrier::Ref
                                && matches!(check, BridgeArgumentCheck::SpecialReject { .. })
                        });
                let interface_number = implementation
                    .filter(|_| edge.implementation_function.is_none())
                    .and_then(|callable| {
                        self.slot_plan
                            .interfaces()
                            .number(PlanKey::Callable(callable))
                    });
                if representation_alike && !needs_special_guard {
                    if let Some(number) = interface_number {
                        implemented.push((identity, DependencyImplementation::Interface(number)));
                        continue;
                    }
                }
                // A body an interface of another file declares, under carriers or checks its
                // interface table entry does not have: the bridge forwards to that entry.
                if let (None, Some(number)) = (implementation_function, interface_number) {
                    implemented.push((
                        identity,
                        DependencyImplementation::Bridge {
                            target: BridgeEntry::Interface(number),
                            declared: carried_signature(
                                &edge.declared_parameters,
                                edge.declared_result,
                                edge.suspend,
                            ),
                            implemented: carried_signature(
                                &edge.implementation_parameters,
                                edge.implementation_result,
                                edge.suspend,
                            ),
                            checks,
                        },
                    ));
                    continue;
                }
                let function = implementation_function.ok_or_else(|| {
                    declined!(
                        "an implementation of a dependency's interface member with no body \
                         here (`{}.{}`)",
                        self.kotlin_name(owner),
                        edge.name
                    )
                })?;
                let key = model::function_key(self.ir, owner, function);
                // The erased entry checks each argument against the override's own parameter, as
                // kotlinc's bridge casts it, wherever the two erase differently (or guards a
                // collection special bridge's foreign arguments).
                let carried_alike = representation_alike
                    && !needs_special_guard
                    && !checks
                        .iter()
                        .any(|check| matches!(check, BridgeArgumentCheck::Cast(_)));
                // A final member a base class emits from its body, or an interface default needing
                // a collection special-bridge wrapper, holds no vtable slot and dispatches to the
                // function outright; binding the default's body directly instead of through its
                // interface-table number is sound because the owner has no vtable slot for `key`.
                let direct_target = (representation_alike
                    && edge.implementation_function == Some(function))
                    || (edge.implementation_function.is_none() && interface_number.is_some());
                if direct_target && self.model.slot(owner, &key).is_none() {
                    if carried_alike {
                        if let Some(declared) =
                            self.functions.get(function as usize).copied().flatten()
                        {
                            implemented
                                .push((identity, DependencyImplementation::Declared(declared)));
                            continue;
                        }
                    } else {
                        implemented.push((
                            identity,
                            DependencyImplementation::Bridge {
                                target: BridgeEntry::Function(function),
                                declared: carried_signature(
                                    &edge.declared_parameters,
                                    edge.declared_result,
                                    edge.suspend,
                                ),
                                implemented: carried_signature(
                                    &edge.implementation_parameters,
                                    edge.implementation_result,
                                    edge.suspend,
                                ),
                                checks,
                            },
                        ));
                        continue;
                    }
                }
                let slot = self.model.slot(owner, &key).ok_or_else(|| {
                    declined!(
                        "an implementation of a dependency's interface member with no slot \
                         (`{}.{}`)",
                        self.kotlin_name(owner),
                        edge.name
                    )
                })?;
                let implementation = if carried_alike {
                    DependencyImplementation::Slot(slot)
                } else {
                    DependencyImplementation::Bridge {
                        target: BridgeEntry::Slot(slot),
                        declared: carried_signature(
                            &edge.declared_parameters,
                            edge.declared_result,
                            edge.suspend,
                        ),
                        implemented: carried_signature(
                            &edge.implementation_parameters,
                            edge.implementation_result,
                            edge.suspend,
                        ),
                        checks,
                    }
                };
                implemented.push((identity, implementation));
            }
            self.record_dependency_property_implementations(owner, &mut implemented)?;
            for default in self.ir.inherited_defaults.get(&name).into_iter().flatten() {
                let krusty::fir::InheritedDefaultBody::DependencyInterfaceMethod(declaration) =
                    default.body
                else {
                    continue;
                };
                let Some(member) = self
                    .callables
                    .callable(declaration)
                    .and_then(|fact| fact.dependency_callable.as_ref())
                    .filter(|member| source_modules.contains(member.module.as_str()))
                else {
                    continue;
                };
                let identity = match &default.name {
                    krusty::fir::InheritedMemberName::Function(_) => Some(member_identity(member)),
                    krusty::fir::InheritedMemberName::PropertyGetter(_) => {
                        property_member_identity(member, false)
                    }
                    krusty::fir::InheritedMemberName::PropertySetter(_) => {
                        property_member_identity(member, true)
                    }
                }
                .ok_or_else(|| {
                    declined!(
                        "an inherited accessor default of a dependency's interface with no \
                         accessor identity (`{}`)",
                        self.kotlin_name(owner)
                    )
                })?;
                if implemented.iter().any(|(known, _)| *known == identity) {
                    continue;
                }
                if let Some(function) =
                    self.inherited_default_function(owner, &identity, declaration, &source_modules)?
                {
                    implemented.push((identity, function));
                }
            }
            current = self.model.layout(owner).superclass;
            if current.is_none() {
                if let Some(record) = self.laid_out_superclass(owner) {
                    for (identity, implementation) in &record.dependency_implementations {
                        if !implemented.iter().any(|(known, _)| known == identity) {
                            implemented.push((identity.clone(), implementation.clone()));
                        }
                    }
                }
            }
        }
        Ok(implemented)
    }
}

impl FileLowering<'_> {
    /// Add to `implemented` the getter and setter `owner` implements each property of another
    /// source module's interface with, by the accessor's identity: its own override's slot in
    /// `tables.0`, or a default of this module's interface at that property's number in `tables.1`.
    fn record_dependency_property_implementations(
        &mut self,
        owner: ClassId,
        implemented: &mut Vec<(Vec<u8>, DependencyImplementation)>,
    ) -> Result<(), Unsupported> {
        let name = self.ir.classes[owner as usize].fq_name_id();
        for edge in self.ir.property_overrides.get(&name).into_iter().flatten() {
            let krusty::fir::ResolvedPropertyOverrideTarget::External(target) = edge.overridden
            else {
                continue;
            };
            if !edge.overridden_is_interface {
                continue;
            }
            let Some(member) = self
                .callables
                .callable(target)
                .and_then(|fact| fact.dependency_callable.as_ref())
            else {
                continue;
            };
            let carried_alike = [
                (Some(edge.declared_type), Some(edge.implementation_type)),
                (edge.declared_receiver, edge.implementation_receiver),
            ]
            .into_iter()
            .all(|(declared, implementation)| {
                declared.map(|ty| model::representation(self.values, ty))
                    == implementation.map(|ty| model::representation(self.values, ty))
            });
            let roles = [false, true]
                .into_iter()
                .filter(|setter| !setter || edge.overridden_setter_value.is_some());
            for setter in roles {
                let identity = property_member_identity(member, setter).ok_or_else(|| {
                    declined!(
                        "a property of a dependency's interface with no accessor identity \
                         (`{}.{}`)",
                        self.kotlin_name(owner),
                        edge.name
                    )
                })?;
                if implemented.iter().any(|(known, _)| *known == identity) {
                    continue;
                }
                let interface_number = match edge.implementation.checked() {
                    Some(krusty::fir::ResolvedPropertyOverrideTarget::Module(property)) => {
                        let key = if setter {
                            PlanKey::Setter(property)
                        } else {
                            PlanKey::Getter(property)
                        };
                        self.slot_plan.interfaces().number(key)
                    }
                    _ => None,
                };
                // An interface's table entry cannot convert between carriers; only a class's
                // accessor, reached through its slot, is bridged.
                if interface_number.is_some() && !carried_alike {
                    return Err(declined!(
                        "a property of a dependency's interface implemented with another carrier \
                         (`{}.{}`)",
                        self.kotlin_name(owner),
                        edge.name
                    ));
                }
                let implementation = if let Some(number) = interface_number {
                    Some(DependencyImplementation::Interface(number))
                } else {
                    let key = if setter {
                        crate::classes::SlotKey::Setter(edge.overridden)
                    } else {
                        crate::classes::SlotKey::Getter(edge.overridden)
                    };
                    self.model.slot(owner, &key).map(|slot| {
                        if carried_alike {
                            DependencyImplementation::Slot(slot)
                        } else {
                            // The accessor takes its member extension's receiver, if any, then
                            // (for a setter) the written value; its getter answers the value.
                            let operands = |value: Ty, receiver: Option<Ty>| {
                                receiver
                                    .into_iter()
                                    .chain(setter.then_some(value))
                                    .collect::<Vec<Ty>>()
                            };
                            let result = |value: Ty| if setter { Ty::Unit } else { value };
                            DependencyImplementation::Bridge {
                                target: BridgeEntry::Slot(slot),
                                checks: Vec::new(),
                                declared: (
                                    operands(edge.declared_type, edge.declared_receiver),
                                    result(edge.declared_type),
                                ),
                                implemented: (
                                    operands(
                                        edge.implementation_type,
                                        edge.implementation_receiver,
                                    ),
                                    result(edge.implementation_type),
                                ),
                            }
                        }
                    })
                }
                .ok_or_else(|| {
                    declined!(
                        "an implementation of a dependency's interface property with no slot \
                         (`{}.{}`)",
                        self.kotlin_name(owner),
                        edge.name
                    )
                })?;
                implemented.push((identity, implementation));
            }
        }
        Ok(())
    }
}

/// `bytes`, then zeros up to the next word.
fn push_padded(contents: &mut Vec<u8>, bytes: &[u8]) {
    contents.extend_from_slice(bytes);
    contents.resize(
        contents.len() + (padded(bytes.len() as u64) as usize - bytes.len()),
        0,
    );
}

/// The parameters and result a bridge of an override carries: those of a `suspend` member end with
/// its continuation, which the checked edge's own parameters leave out.
fn carried_signature(parameters: &[Ty], result: Ty, suspend: bool) -> (Vec<Ty>, Ty) {
    let (parameters, result) =
        krusty::backend::class_tables::module_slots::carried(parameters, result, suspend);
    (parameters.into_vec(), result)
}
