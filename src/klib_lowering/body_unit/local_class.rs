//! Installing a same-library class into the unit that lowers its bodies, and linking calls of
//! the members it installs.

use super::super::function_type_invoke::InvokeImplementation;
use super::*;
use crate::ir::{IrExpr, IrFile};
use crate::klib_libraries::FileLocalFunctionKind;
use crate::metadata::klib_ir::KlibIrSignature;

mod constructors;

impl<'s> Linker<'_, 's> {
    pub(super) fn install_local_class(
        &mut self,
        ir: &mut IrFile,
        prepared: Box<super::super::same_library_class::PreparedLocalClass<'s>>,
        selected: &KlibIrSignature,
    ) -> Result<super::super::same_library_class::LocalConstructor, KlibBodyDeclineReason> {
        self.install_class(ir, prepared, selected, None)
    }

    /// Install `prepared` in this unit. A public class's `constructor` publishes its allocation,
    /// and each of its public members is published under its own identity, so a caller outside
    /// the unit names them as it names any other emitted dependency declaration.
    pub(super) fn install_class(
        &mut self,
        ir: &mut IrFile,
        mut prepared: Box<super::super::same_library_class::PreparedLocalClass<'s>>,
        selected: &KlibIrSignature,
        constructor: Option<&KlibDependencyCallable>,
    ) -> Result<super::super::same_library_class::LocalConstructor, KlibBodyDeclineReason> {
        if ir.class_id_by_name(prepared.classifier).is_some() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "different dependency identities claim the same materialized classifier".to_owned(),
            ));
        }
        // A same-library superclass is installed first, and the class's constructor passes it the
        // constructor parameters its delegation names. A class without a primary constructor
        // delegates from each of its constructors that leaves the class.
        let superclass = match &prepared.superclass {
            Some(superclass) => Some(self.link_superclass(ir, superclass)?),
            None => None,
        };
        let mut secondary_superclasses = Vec::with_capacity(prepared.secondaries.len());
        for secondary in &prepared.secondaries {
            secondary_superclasses.push(match &secondary.delegation {
                super::super::same_library_class::SecondaryDelegation::Super(Some(superclass)) => {
                    Some(self.link_superclass(ir, superclass)?)
                }
                _ => None,
            });
        }
        // The class's own library's non-public interfaces are installed before it, so its members
        // name the members they override.
        for interface in &prepared.local_interfaces {
            self.install_local_interface(ir, interface)?;
        }
        let mut class = super::super::same_library_class::installed_class(&prepared);
        if !prepared.has_primary {
            class.has_primary_ctor = false;
            class.ctor_args.clear();
            let mut names = secondary_superclasses
                .iter()
                .flatten()
                .map(|(name, _, _, _)| *name);
            if let Some(name) = names.next() {
                if names.any(|other| other != name) {
                    return Err(KlibBodyDeclineReason::SignatureMismatch(
                        "constructors of a class delegate to different superclasses".to_owned(),
                    ));
                }
                class.superclass = name;
            }
        }
        // The initializer lowers the arguments the constructor passes, as its body reads them.
        let mut external_super_constructor = None;
        if let Some((name, params, target, external)) = superclass {
            external_super_constructor = external;
            class.superclass = name;
            class.super_ctor_params = params;
            if let Some(target) = target {
                class.super_ctor = target;
            } else if ir
                .class_id_by_name(name)
                .is_some_and(|id| !ir.classes[id as usize].has_primary_ctor)
            {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a delegation to a superclass without a primary constructor names no selected \
                     constructor"
                        .to_owned(),
                ));
            }
        }
        let class_id = ir.add_class(class);
        if let Some(target) = external_super_constructor {
            ir.external_super_constructors.insert(
                prepared.classifier,
                crate::ir::IrExternalConstructorTarget::unresolved(target),
            );
        }
        // A value class private to its library has no checked declaration of its own: its one
        // field is the declaration, which the target reads to carry the value unboxed.
        if let (true, [field]) = (prepared.value, prepared.fields.as_slice()) {
            ir.insert_external_value_class_name(prepared.classifier, field.ty);
        }
        if prepared
            .members
            .iter()
            .any(|member| member.header.suspends())
        {
            self.publish_continuation_owner(
                ir,
                &prepared.key.module,
                prepared.classifier,
                prepared.init_header.type_parameters(),
            )?;
        }
        if let Some(naming) = prepared.naming.clone() {
            ir.local_class_name_provenance.insert(class_id, naming);
        }
        ir.record_declared_class_self_type(prepared.classifier, prepared.self_type);
        let mut constructors =
            self.install_local_secondaries(ir, class_id, &mut prepared, secondary_superclasses)?;
        let constructor_signature = prepared.constructor_symbol.signature.clone();
        let identity = self.active_identity.clone();
        let init = declare_function(ir, &prepared.init_header);
        ir.set_method_visibility(init, crate::types::Visibility::Private);
        let index = u32::try_from(ir.classes[class_id as usize].methods.len())
            .expect("a method index fits u32");
        ir.classes[class_id as usize].methods.push(init);
        ir.note_class_method(class_id, init);
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(receiver, prepared.self_type);
        // The initialization takes the constructor's parameters, an outer instance among them,
        // at the slots the constructor numbers them.
        let args = prepared
            .init_header
            .params()
            .iter()
            .enumerate()
            .map(|(index, ty)| {
                let value = ir.add_expr(IrExpr::GetValue(
                    u32::try_from(index + 1).expect("a value index fits u32"),
                ));
                ir.set_logical_type(value, *ty);
                Some(value)
            })
            .collect();
        let initialize = ir.add_expr(IrExpr::MethodCall {
            class: class_id,
            index,
            receiver,
            args,
            type_arguments: Box::default(),
        });
        ir.set_logical_type(initialize, Ty::Unit);
        ir.classes[class_id as usize].init_body = Some(initialize);
        self.pending.push_back(PendingBody {
            identity: identity.clone(),
            arena: prepared.arena,
            symbol: prepared.constructor_symbol,
            statements: &[],
            header: prepared.init_header,
            function: init,
            initialization: None,
            value_member: None,
            local_body: Some(super::super::same_library_class::LocalBody::Initialize(
                super::super::same_library_class::LocalInitialize {
                    class: class_id,
                    declaring: prepared.declaring,
                    receiver_symbol: prepared.receiver_symbol,
                    receiver_ty: prepared.receiver_ty,
                    fields: prepared.stored.clone(),
                    steps: prepared.steps,
                    outer: prepared.outer,
                    value: prepared.value,
                    superclass_arguments: prepared
                        .superclass
                        .map(|superclass| superclass.arguments)
                        .unwrap_or_default(),
                },
            )),
            static_initialization: None,
            constructor_instance: None,
            abstract_slot: false,
        });
        if let Some(constructor) = constructor {
            self.classes.insert(constructor.clone(), class_id);
        }
        for member in prepared.members {
            let function = declare_function(ir, &member.header);
            self.publish_member_signature(ir, &prepared.key.module, function, &member)?;
            let declaration = match &member.signature {
                KlibIrSignature::Public(signature) => {
                    Some(KlibDeclarationSignature::Public(signature.clone()))
                }
                KlibIrSignature::Accessor(signature) => {
                    Some(KlibDeclarationSignature::Accessor(signature.clone()))
                }
                _ => None,
            };
            // A private member is called only by its class's members in this unit; no provider
            // publishes it to a caller outside the class.
            let published = match (constructor, declaration) {
                (Some(_), Some(declaration))
                    if member.visibility != crate::types::Visibility::Private =>
                {
                    match self
                        .sources
                        .bodies
                        .linked_origin(&prepared.key.module, &declaration)
                    {
                        KlibCalleeOrigin::Exact(identity) => Some(identity),
                        KlibCalleeOrigin::Missing => None,
                        KlibCalleeOrigin::Ambiguous => {
                            return Err(KlibBodyDeclineReason::SignatureMismatch(
                                "two libraries serialize one class member".to_owned(),
                            ))
                        }
                    }
                }
                _ => None,
            };
            ir.set_method_visibility(
                function,
                if published.is_some() {
                    member.visibility
                } else {
                    crate::types::Visibility::Private
                },
            );
            if let Some(identity) = published {
                if ir.functions[function as usize].dispatch_receiver.is_some() {
                    self.member_receivers
                        .insert(identity.clone(), prepared.self_type);
                }
                self.functions.insert(identity, function);
            }
            // An inline member is expanded into every call and never dispatched, as one of a
            // class the library publishes is, so the class carries no method for it.
            if super::inline_functions::declares_inline(member.function) {
                super::inline_functions::declare(
                    ir,
                    function,
                    member.function,
                    &member.header,
                    None,
                    &mut |name| self.is_interface(name),
                )?;
            } else {
                ir.classes[class_id as usize].methods.push(function);
                ir.note_class_method(class_id, function);
            }
            self.local_functions.insert(
                super::super::same_library_class::LocalIdentity {
                    module: prepared.key.module.clone(),
                    signature: member.signature.clone(),
                },
                LocalFunction {
                    function,
                    class: prepared.key.clone(),
                    formals: member.formals.clone(),
                },
            );
            if let Some(binding) = &member.runtime_binding {
                ir.runtime_bindings.insert(function, binding.clone());
            }
            let bodyless = member.is_abstract
                || matches!(
                    member.runtime_binding,
                    Some(crate::ir::RuntimeBinding::Entry(_))
                );
            if !bodyless {
                self.pending.push_back(PendingBody {
                    identity: identity.clone(),
                    arena: prepared.arena,
                    symbol: member.symbol,
                    statements: member.statements,
                    header: member.header,
                    function,
                    initialization: None,
                    value_member: None,
                    local_body: Some(super::super::same_library_class::LocalBody::Member(
                        super::super::same_library_class::LocalMemberFields {
                            class: class_id,
                            declaring: prepared.declaring,
                            receiver: prepared.self_type,
                            fields: prepared.stored.clone(),
                            properties: prepared.properties.clone(),
                            outer: prepared.outer,
                            value: prepared.value,
                            enclosing: prepared.enclosing.and_then(
                                |(classifier, declaration, receiver)| {
                                    super::super::body_lowering::EnclosingStorage::of(
                                        ir,
                                        classifier,
                                        declaration,
                                        receiver,
                                    )
                                },
                            ),
                        },
                    )),
                    static_initialization: None,
                    constructor_instance: None,
                    abstract_slot: false,
                });
            }
            publish_overrides(
                ir,
                prepared.classifier,
                function,
                &member.function_type_invokes,
                &member.overrides,
                self.sources.externals,
                self.sources.declarations,
            )?;
            self.record_installed_overrides(
                ir,
                class_id,
                function,
                &prepared.key.module,
                &member.installed_overrides,
            )?;
        }
        self.declare_inherited_members_in(
            ir,
            &prepared.key.module,
            &prepared.key.signature,
            prepared.classifier,
        )?;
        if prepared.has_primary {
            constructors.insert(
                constructor_signature,
                super::super::same_library_class::LocalConstructor {
                    declaration: prepared.declaration,
                    target: crate::ir::IrConstructorTarget {
                        ordinal: 0,
                        access: prepared.access,
                    },
                    object: prepared.object,
                },
            );
        }
        let constructor = constructors.get(selected).cloned().ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "a selected constructor was not installed with its declaring class".to_owned(),
            )
        })?;
        self.local_classes.insert(
            prepared.key,
            super::super::same_library_class::MaterializedLocalClass {
                class: class_id,
                classifier: prepared.classifier,
                constructors,
                formals: prepared.formals,
                supertypes: prepared.supertypes,
                self_type: prepared.self_type,
                class_type_parameters: prepared.class_type_parameters,
            },
        );
        Ok(constructor)
    }

    /// Record that `function`, a method of the installed class `class`, overrides each member of
    /// an installed interface of `module` that `overridden` names. The interface member and the
    /// override share one signature: a member whose signature differs would need a bridge, which
    /// an installed interface does not have.
    fn record_installed_overrides(
        &self,
        ir: &mut IrFile,
        class: crate::ir::ClassId,
        function: crate::ir::FunId,
        module: &str,
        overridden: &[KlibIrSignature],
    ) -> Result<(), KlibBodyDeclineReason> {
        for signature in overridden {
            let key = super::super::same_library_class::LocalIdentity {
                module: module.to_owned(),
                signature: signature.clone(),
            };
            let Some(member) = self.local_functions.get(&key) else {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an overridden non-public interface member was not installed".to_owned(),
                ));
            };
            let declared = &ir.functions[member.function as usize];
            let implementation = &ir.functions[function as usize];
            let parameters = super::super::klib_types::KlibTypeParameters::default();
            let classes = self.declared_classes();
            if ir.suspend_funs.contains(&member.function) != ir.suspend_funs.contains(&function)
                || !overrides_without_bridge(
                    &|sub, sup| classes.is_subtype(&parameters, sub, sup),
                    (&declared.params, declared.ret),
                    (&implementation.params, implementation.ret),
                )
            {
                return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "an override of a non-public interface member with another signature",
                ));
            }
            let edge = crate::ir::IrInstalledOverride {
                implementation: function,
                overridden: member.function,
            };
            ir.classes[class as usize]
                .installed_interface_overrides
                .push(edge);
        }
        Ok(())
    }

    /// The constructor a file-local construction invokes: one of a class already installed for
    /// this library, or the constructor of a class prepared and installed now.
    pub(super) fn link_constructor_of_local_class(
        &mut self,
        ir: &mut IrFile,
        callee: &KlibIrSignature,
    ) -> Result<super::super::same_library_class::LocalConstructor, KlibBodyDeclineReason> {
        let module = self.active_module.clone();
        let bodies = self.sources.bodies;
        let callees = self.sources.callees;
        match super::super::same_library_class::link(
            super::super::same_library_class::LocalClassSource {
                bodies,
                declarations: self.sources.declarations,
                classes: callees.class_type_oracle(),
                module: &module,
                validate_root: &|root| callees.validate_root_constructor(&module, root, bodies),
            },
            callee,
            self.local_classes,
        )? {
            super::super::same_library_class::LocalLink::Ready(constructor) => Ok(constructor),
            super::super::same_library_class::LocalLink::Prepared(prepared) => {
                self.install_local_class(ir, prepared, callee)
            }
        }
    }

    /// Whether `signature` names a non-public interface of this library.
    pub(super) fn names_local_interface(&self, signature: &KlibIrSignature) -> bool {
        self.sources
            .bodies
            .module_local_class(&self.active_module, signature)
            .is_some_and(|(_, class)| {
                crate::metadata::semantic::class_kind(class.base.flags)
                    == crate::libraries::TypeKind::Interface
            })
    }

    /// Declare on the object literal `owner`, which the body being lowered serializes at
    /// `signature`, the members it inherits without overriding them.
    pub(super) fn declare_inherited_members(
        &mut self,
        ir: &mut IrFile,
        signature: &KlibIrSignature,
        owner: TypeName,
    ) -> Result<(), KlibBodyDeclineReason> {
        let module = self.active_module.clone();
        self.declare_inherited_members_in(ir, &module, signature, owner)
    }

    /// Declare on `owner`, the class `module` serializes at `signature`, each member it inherits
    /// from a supertype without overriding it, with the interface declarations it implements
    /// with that body: an interface default only dispatch reaches among them.
    fn declare_inherited_members_in(
        &mut self,
        ir: &mut IrFile,
        module: &str,
        signature: &KlibIrSignature,
        owner: TypeName,
    ) -> Result<(), KlibBodyDeclineReason> {
        let inherited = self
            .sources
            .bodies
            .inherited_implementations_of(module, signature)
            .map_err(|reason| KlibBodyDeclineReason::SignatureMismatch(reason.to_owned()))?;
        for (body, implemented) in &inherited {
            self.declare_inherited_implementation(ir, owner, body, implemented)?;
        }
        Ok(())
    }

    /// Install the non-public interface `signature` of this library in the unit, with its abstract
    /// members declared, so a type test or a member call of it has a class to name.
    pub(super) fn install_local_interface(
        &mut self,
        ir: &mut IrFile,
        signature: &KlibIrSignature,
    ) -> Result<(), KlibBodyDeclineReason> {
        let module = self.active_module.clone();
        let bodies = self.sources.bodies;
        let callees = self.sources.callees;
        match super::super::same_library_class::link_interface(
            super::super::same_library_class::LocalClassSource {
                bodies,
                declarations: self.sources.declarations,
                classes: callees.class_type_oracle(),
                module: &module,
                validate_root: &|root| callees.validate_root_constructor(&module, root, bodies),
            },
            signature,
            self.local_classes,
        )? {
            super::super::same_library_class::InterfaceLink::Ready => Ok(()),
            super::super::same_library_class::InterfaceLink::Prepared(prepared) => {
                self.install_interface(ir, prepared)
            }
        }
    }

    fn install_interface(
        &mut self,
        ir: &mut IrFile,
        prepared: Box<super::super::same_library_class::PreparedLocalInterface<'s>>,
    ) -> Result<(), KlibBodyDeclineReason> {
        for interface in &prepared.local_interfaces {
            self.install_local_interface(ir, interface)?;
        }
        if ir.class_id_by_name(prepared.classifier).is_some() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "different dependency identities claim the same materialized classifier".to_owned(),
            ));
        }
        let class = super::super::same_library_class::installed_interface(&prepared);
        let class_id = ir.add_class(class);
        if prepared
            .members
            .iter()
            .any(|member| member.header.suspends())
        {
            self.publish_continuation_owner(
                ir,
                &prepared.key.module,
                prepared.classifier,
                &prepared.types,
            )?;
        }
        ir.record_declared_class_self_type(prepared.classifier, prepared.self_type);
        for member in prepared.members {
            let function = declare_function(ir, &member.header);
            self.publish_member_signature(ir, &prepared.key.module, function, &member)?;
            ir.classes[class_id as usize].methods.push(function);
            ir.note_class_method(class_id, function);
            self.local_functions.insert(
                super::super::same_library_class::LocalIdentity {
                    module: prepared.key.module.clone(),
                    signature: member.signature.clone(),
                },
                LocalFunction {
                    function,
                    class: prepared.key.clone(),
                    formals: member.formals.clone(),
                },
            );
            if !member.is_abstract {
                // A default implementation reads no field: an interface stores none.
                self.pending.push_back(PendingBody {
                    identity: self.active_identity.clone(),
                    arena: prepared.arena,
                    symbol: member.symbol,
                    statements: member.statements,
                    header: member.header,
                    function,
                    initialization: None,
                    value_member: None,
                    local_body: Some(super::super::same_library_class::LocalBody::Member(
                        super::super::same_library_class::LocalMemberFields {
                            class: class_id,
                            declaring: prepared.declaring,
                            receiver: prepared.self_type,
                            fields: Vec::new(),
                            properties: Vec::new(),
                            outer: None,
                            enclosing: None,
                            value: false,
                        },
                    )),
                    static_initialization: None,
                    constructor_instance: None,
                    abstract_slot: false,
                });
            }
            publish_overrides(
                ir,
                prepared.classifier,
                function,
                &member.function_type_invokes,
                &member.overrides,
                self.sources.externals,
                self.sources.declarations,
            )?;
        }
        self.local_classes.insert(
            prepared.key,
            super::super::same_library_class::MaterializedLocalClass {
                class: class_id,
                classifier: prepared.classifier,
                constructors: HashMap::default(),
                formals: prepared.formals,
                supertypes: prepared.supertypes,
                self_type: prepared.self_type,
                class_type_parameters: prepared.class_type_parameters,
            },
        );
        Ok(())
    }

    /// Publish the generic signature a generated continuation of a member of `class` declares its
    /// frame's formals from. A class that declares no formal has none to publish.
    pub(super) fn publish_continuation_owner(
        &self,
        ir: &mut IrFile,
        module: &str,
        class: crate::types::TypeName,
        types: &super::super::klib_types::KlibTypeParameters,
    ) -> Result<(), KlibBodyDeclineReason> {
        let Some(declared) = ir.class_id_by_name(class) else {
            return Ok(());
        };
        let declared = &ir.classes[declared as usize];
        let names = declared.type_params.clone();
        let supers = declared.supertypes.clone();
        self.publish_owner_signature(ir, module, class, &names, supers, types)
    }

    /// A suspend member of a generic class builds a continuation frame that declares the class's
    /// formals, so its owner publishes its signature as an installed class does: the materialized
    /// value class the member belongs to, or the interface of a default-bodied member the unit
    /// lowers as a function without materializing it.
    pub(super) fn publish_suspend_member_owner(
        &self,
        ir: &mut IrFile,
        module: &str,
        header: &super::super::function_lowering::FunctionHeader,
        (value_member, selected): (Option<&MemberClass<'s>>, Option<KlibBodyCallable<'s>>),
    ) -> Result<(), KlibBodyDeclineReason> {
        if !header.suspends() {
            return Ok(());
        }
        if let Some(member) = value_member {
            return self.publish_continuation_owner(
                ir,
                module,
                ir.classes[member.class as usize].fq_name_id(),
                header.type_parameters(),
            );
        }
        match selected
            .and_then(KlibBodyCallable::class_contract)
            .filter(|contract| contract.emits_default_members())
        {
            Some(contract) => {
                self.publish_default_member_owner(ir, module, contract, header.type_parameters())
            }
            None => Ok(()),
        }
    }

    /// Publish the generic signature of the interface that owns a default-bodied suspend member
    /// the unit lowers as a function without materializing the interface: its frame declares the
    /// interface's formals, which the class contract names.
    pub(super) fn publish_default_member_owner(
        &self,
        ir: &mut IrFile,
        module: &str,
        contract: &crate::libraries::KlibBodyClassContract,
        types: &super::super::klib_types::KlibTypeParameters,
    ) -> Result<(), KlibBodyDeclineReason> {
        let names = contract
            .parameters
            .formals
            .iter()
            .filter_map(|formal| formal.ty_param_name().map(str::to_owned))
            .collect::<Vec<_>>();
        self.publish_owner_signature(ir, module, contract.classifier, &names, Vec::new(), types)
    }

    fn publish_owner_signature(
        &self,
        ir: &mut IrFile,
        module: &str,
        class: crate::types::TypeName,
        names: &[String],
        supers: Vec<Ty>,
        types: &super::super::klib_types::KlibTypeParameters,
    ) -> Result<(), KlibBodyDeclineReason> {
        if names.is_empty() || ir.class_signature_name(class).is_some() {
            return Ok(());
        }
        let type_params = names
            .iter()
            .map(|name| {
                super::super::function_lowering::continuation_type_parameter(types, name, |bound| {
                    self.bound_is_interface(module, types, bound)
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        ir.insert_class_signature_name(
            class,
            crate::ir::IrGenericSig {
                type_params,
                params: Vec::new(),
                ret: None,
                supers,
            },
        );
        Ok(())
    }

    fn publish_member_signature(
        &self,
        ir: &mut IrFile,
        module: &str,
        function: FunId,
        member: &super::super::same_library_class::PreparedMember<'_>,
    ) -> Result<(), KlibBodyDeclineReason> {
        if !member.formals.is_empty() {
            let types = member.header.type_parameters();
            let type_params = member
                .formals
                .iter()
                .map(|(name, _)| {
                    super::super::function_lowering::continuation_type_parameter(
                        types,
                        name.as_str(),
                        |bound| self.bound_is_interface(module, types, bound),
                    )
                })
                .collect::<Result<Vec<_>, _>>()?;
            let declaration = &ir.functions[function as usize];
            ir.signatures.insert(
                function,
                crate::ir::IrGenericSig {
                    type_params,
                    params: declaration.params.clone(),
                    ret: Some(declaration.ret),
                    supers: Vec::new(),
                },
            );
        }
        Ok(())
    }

    pub(super) fn bound_is_interface(
        &self,
        module: &str,
        types: &super::super::klib_types::KlibTypeParameters,
        name: TypeName,
    ) -> Result<bool, KlibBodyDeclineReason> {
        use crate::klib_libraries::LocatedClass;
        if let Some(record) = self.sources.declarations.classifier(name) {
            return Ok(record.is_interface());
        }
        let missing = || {
            KlibBodyDeclineReason::SignatureMismatch(format!(
                "a type-parameter bound `{name:?}` has no exact serialized class declaration"
            ))
        };
        // A bound a library whose bodies are not read declares (`Any` among them) is answered by
        // its published metadata, as the provider answers for every other classifier.
        let published = || {
            self.sources
                .declarations
                .classifier(name)
                .map(|record| record.is_interface())
                .ok_or_else(missing)
        };
        let bodies = self.sources.bodies;
        let class = match types.bound_classifier(name) {
            None => return published(),
            Some(KlibIrSignature::Public(signature)) => {
                match bodies.public_class(module, signature) {
                    LocatedClass::One(class) => class,
                    LocatedClass::Missing => return published(),
                    LocatedClass::Several => {
                        return Err(KlibBodyDeclineReason::SignatureMismatch(format!(
                            "multiple libraries serialize type-parameter bound `{name:?}`"
                        )));
                    }
                }
            }
            Some(signature) => bodies
                .module_declared_class(module, signature)
                .map(|(_, class)| class)
                .ok_or_else(missing)?,
        };
        Ok(crate::metadata::semantic::class_kind(class.base.flags)
            == crate::libraries::TypeKind::Interface)
    }

    /// A property private to its file, read through its file-local getter: the member of a class
    /// private to the file, or the top-level property the module declares.
    pub(super) fn link_declared_file_private_property(
        &mut self,
        ir: &mut IrFile,
        getter: &KlibIrSignature,
        property: &KlibIrSymbol,
    ) -> Result<EmittedProperty, KlibBodyDeclineReason> {
        let &KlibIrSignature::FileLocal { file, slot } = getter else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property private to its file whose getter is not file-local",
            ));
        };
        match self
            .sources
            .bodies
            .file_local_function_kind(&self.active_module, file, slot)
        {
            FileLocalFunctionKind::TopLevel => {}
            FileLocalFunctionKind::ClassMember => {
                return self.link_file_local_member_property(ir, getter, property)
            }
            FileLocalFunctionKind::Undeclared => {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a property private to its file whose getter no library declares",
                ))
            }
        }
        let identity = match self.file_local_origin(file, slot) {
            KlibCalleeOrigin::Exact(identity) => identity,
            KlibCalleeOrigin::Missing => {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a property private to its file whose getter no library declares",
                ))
            }
            KlibCalleeOrigin::Ambiguous => {
                return Err(KlibBodyDeclineReason::UnsupportedOperation(
                    "a property private to its file whose getter several libraries declare",
                ))
            }
        };
        let Some(name) =
            self.sources
                .bodies
                .top_level_property_name(&identity.module, property, getter)
        else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property private to its file that no single property declares with its getter",
            ));
        };
        let name = Box::<str>::from(name);
        let linked = self.link_local_function(ir, getter)?;
        let Callee::Local {
            function: getter, ..
        } = linked.callee
        else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property private to its file whose getter is not a function of this unit",
            ));
        };
        if linked.receiver.is_some() || !linked.params.is_empty() {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property private to its file whose getter takes a receiver or parameters",
            ));
        }
        Ok(EmittedProperty {
            name,
            getter,
            owner: None,
            ret: linked.ret,
        })
    }

    /// A property of a class private to its file, read through its file-local getter: the class
    /// the getter's receiver names owns it, and no top-level declaration does.
    pub(super) fn link_file_local_member_property(
        &mut self,
        ir: &mut IrFile,
        getter: &KlibIrSignature,
        property: &KlibIrSymbol,
    ) -> Result<EmittedProperty, KlibBodyDeclineReason> {
        let Some(name) = self.sources.bodies.file_local_member_property_name(
            &self.active_module,
            property,
            getter,
        ) else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property private to its file whose getter no library declares",
            ));
        };
        let name = Box::<str>::from(name);
        let linked = self.link_local_function(ir, getter)?;
        let (
            Callee::Local {
                function: getter, ..
            },
            Some(owner),
        ) = (linked.callee, linked.receiver)
        else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property of a class private to its file whose getter is not a member of this unit",
            ));
        };
        if !linked.params.is_empty() || !linked.class_type_parameters.is_empty() {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a property of a class private to its file whose getter takes parameters or type parameters",
            ));
        }
        Ok(EmittedProperty {
            name,
            getter,
            owner: Some(owner),
            ret: linked.ret,
        })
    }

    pub(super) fn link_local_member(
        &mut self,
        ir: &mut IrFile,
        signature: &KlibIrSignature,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        let module = self.active_module.clone();
        // A call of a fake override of a member of a class private to its file names a
        // signature no declaration has; it stands for the declaration it inherits.
        let inherited = self
            .sources
            .bodies
            .module_inherited_file_private_function(&module, signature);
        let signature = inherited.as_ref().unwrap_or(signature);
        let key = super::super::same_library_class::LocalIdentity {
            module: module.clone(),
            signature: signature.clone(),
        };
        if self.local_functions.contains_key(&key) {
            return self.linked_local_member(ir, &key);
        }
        let serialized = self
            .sources
            .bodies
            .module_local_function(&module, signature);
        let Some((arena, function)) = serialized else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a call of a file-private declaration",
            ));
        };
        if function.constructor {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a call of a file-private constructor",
            ));
        }
        let Some((class_arena, class)) = self
            .sources
            .bodies
            .module_class_declaring(&module, signature)
        else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a call of a file-private declaration",
            ));
        };
        if !std::ptr::eq(arena, class_arena) {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a member is not in its class".to_owned(),
            ));
        }
        if crate::metadata::semantic::class_kind(class.base.flags)
            == crate::libraries::TypeKind::Interface
        {
            self.install_local_interface(ir, &class.base.symbol.signature)?;
            return self.linked_local_member(ir, &key);
        }
        let constructor =
            super::super::same_library_class::initializing_constructor(class_arena, class)?
                .base
                .symbol
                .signature
                .clone();
        self.link_local_constructor(ir, &constructor)?;
        self.linked_local_member(ir, &key)
    }

    /// The superclass constructor a delegation reaches: its class, its parameters, and its place
    /// among that class's constructors when this unit lays the class out.
    fn link_superclass(
        &mut self,
        ir: &mut IrFile,
        superclass: &super::super::same_library_class::LocalSuperclass<'s>,
    ) -> Result<constructors::LinkedSuperclass, KlibBodyDeclineReason> {
        let (declaration, target, external) = match superclass.constructor {
            super::super::same_library_class::SuperclassConstructor::Local(signature) => {
                let linked = self.link_local_constructor(ir, signature)?;
                (linked.declaration, Some(linked.target), None)
            }
            super::super::same_library_class::SuperclassConstructor::Library {
                signature,
                classifier,
            } => {
                // The superclass delegation must link to a constructor of the named library
                // classifier, which may be realized outside this unit.
                let linked =
                    self.link_constructor(ir, signature, super::ConstructorRole::Delegation)?;
                if linked.declaration.classifier != classifier {
                    return Err(KlibBodyDeclineReason::UnsupportedOperation(
                        "a superclass delegation links to a constructor of another classifier",
                    ));
                }
                // A superclass the target lays out itself (a runtime exception) is constructed
                // from the dependency constructor the delegation selected, as a member class
                // extending it is.
                let external = match (linked.materialized, linked.target) {
                    (None, super::super::body_lowering::ConstructorTarget::External(target)) => {
                        Some(target)
                    }
                    _ => None,
                };
                (linked.declaration, linked.materialized, external)
            }
        };
        let params = declaration.declared_parameters().to_vec();
        if params.len() != superclass.arguments.len() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a superclass delegation passes another number of arguments".to_owned(),
            ));
        }
        Ok((declaration.classifier, params, target, external))
    }

    /// The object a body of this library reads under the non-public `signature`, installed in
    /// this unit by its private constructor, which creates its one instance.
    pub(super) fn install_local_object(
        &mut self,
        ir: &mut IrFile,
        signature: &KlibIrSignature,
    ) -> Result<crate::types::TypeName, KlibBodyDeclineReason> {
        let module = self.active_module.clone();
        let Some(classifier) =
            super::super::same_library_class::classifier(self.sources.bodies, &module, signature)?
        else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a file-private object value",
            ));
        };
        let Some((arena, class)) = self.sources.bodies.module_local_class(&module, signature)
        else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a file-private object value",
            ));
        };
        let constructor = super::super::same_library_class::initializing_constructor(arena, class)?
            .base
            .symbol
            .signature
            .clone();
        if !self.link_local_constructor(ir, &constructor)?.object {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an object value names a class other than an object".to_owned(),
            ));
        }
        Ok(classifier)
    }

    pub(super) fn linked_installed_member(
        &self,
        ir: &IrFile,
        key: &super::super::same_library_class::LocalIdentity,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        self.linked_local_member(ir, key)
    }

    fn linked_local_member(
        &self,
        ir: &IrFile,
        key: &super::super::same_library_class::LocalIdentity,
    ) -> Result<LinkedCallee, KlibBodyDeclineReason> {
        let Some(registered) = self.local_functions.get(key) else {
            return Err(KlibBodyDeclineReason::UnsupportedOperation(
                "a call of a file-private declaration",
            ));
        };
        let Some(class) = self.local_classes.get(&registered.class) else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a member's class was not materialized".to_owned(),
            ));
        };
        let serialized = match &key.signature {
            KlibIrSignature::Public(signature) => {
                self.sources.bodies.function(&KlibDependencyCallable {
                    module: key.module.clone(),
                    declaration: KlibDeclarationSignature::Public(signature.clone()),
                })
            }
            KlibIrSignature::Accessor(signature) => {
                self.sources.bodies.function(&KlibDependencyCallable {
                    module: key.module.clone(),
                    declaration: KlibDeclarationSignature::Accessor(signature.clone()),
                })
            }
            local => self
                .sources
                .bodies
                .module_local_function(&key.module, local),
        };
        let Some((_, declaration)) = serialized else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a materialized member has no serialized declaration".to_owned(),
            ));
        };
        Ok(super::super::same_library_class::linked_member(
            class,
            (registered.function, &registered.formals),
            ir,
            super::parameter_defaults(declaration),
        ))
    }
}

fn publish_overrides(
    ir: &mut IrFile,
    owner: crate::types::TypeName,
    function: crate::ir::FunId,
    function_type_invokes: &[KlibPublicIdSignature],
    overrides: &[super::super::same_library_class::MemberOverride],
    externals: &HashMap<KlibDependencyCallable, EmittedDependencyCallable>,
    declarations: &dyn crate::symbol_source::SymbolSource,
) -> Result<(), KlibBodyDeclineReason> {
    let implementation = &ir.functions[function as usize];
    let implementation_parameters = implementation.params.clone();
    let implementation_result = implementation.ret;
    let name = implementation.name.clone();
    let suspend = ir.suspend_funs.contains(&function);
    let parameter_identities = (0..implementation_parameters.len())
        .map(|ordinal| crate::fir::ResolvedParameterIdentity::Unnamed {
            ordinal: u32::try_from(ordinal).expect("a parameter ordinal fits u32"),
        })
        .collect::<Vec<_>>();
    for signature in function_type_invokes {
        super::super::function_type_invoke::publish_signature(
            declarations,
            ir,
            signature,
            InvokeImplementation {
                implementation: None,
                function: Some(function),
                owner,
                name: &name,
                parameters: &implementation_parameters,
                parameter_identities: &parameter_identities,
                result: implementation_result,
                suspend,
            },
        )?;
    }
    for edge in overrides {
        let external = registered_override_handle(&edge.identity, externals, declarations)?;
        if edge.suspend != suspend {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an override's suspend modifier differs from its member declaration".to_owned(),
            ));
        }
        if edge.declared_parameters.len() != implementation_parameters.len()
            || edge.applied_parameters.len() != implementation_parameters.len()
        {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an override's parameters differ from its interface member".to_owned(),
            ));
        }
        ir.function_overrides
            .entry(owner)
            .or_default()
            .push(crate::ir::IrFunctionOverride {
                implementation: crate::fir::ResolvedFunctionOverrideTarget::External(
                    external.target(),
                ),
                implementation_function: Some(function),
                implementation_forwarder: None,
                implementation_owner: owner,
                overridden: crate::fir::ResolvedFunctionOverrideTarget::External(external.target()),
                overridden_owner: edge.owner,
                overridden_semantic_role: edge.semantic_role,
                collection_barrier: None,
                overridden_is_interface: edge.is_interface,
                name: name.clone(),
                declared_parameters: edge.declared_parameters.clone(),
                declared_result: edge.declared_result,
                applied_parameters: edge.applied_parameters.clone(),
                applied_result: edge.applied_result,
                implementation_parameters: implementation_parameters.clone(),
                implementation_parameter_identities: implementation_parameters
                    .iter()
                    .enumerate()
                    .map(
                        |(ordinal, _)| crate::fir::ResolvedParameterIdentity::Unnamed {
                            ordinal: u32::try_from(ordinal).expect("a parameter ordinal fits u32"),
                        },
                    )
                    .collect(),
                overridden_parameter_identities: if edge.declared_parameter_identities.is_empty() {
                    edge.declared_parameters
                        .iter()
                        .enumerate()
                        .map(
                            |(ordinal, _)| crate::fir::ResolvedParameterIdentity::Unnamed {
                                ordinal: u32::try_from(ordinal)
                                    .expect("a parameter ordinal fits u32"),
                            },
                        )
                        .collect()
                } else {
                    edge.declared_parameter_identities.clone()
                },
                implementation_result,
                suspend,
                has_kotlin_superclass_override: false,
                depth: 1,
            });
    }
    Ok(())
}

/// The provider handle of an authenticated override. The call closure may already carry the same
/// handle when a body calls the member; a body that only constructs the class still publishes it.
pub(super) fn registered_override_handle(
    identity: &KlibDependencyCallable,
    externals: &HashMap<KlibDependencyCallable, EmittedDependencyCallable>,
    declarations: &dyn crate::symbol_source::SymbolSource,
) -> Result<EmittedDependencyCallable, KlibBodyDeclineReason> {
    if let Some((target, realization)) = declarations.external_callable_by_dependency(identity) {
        if realization.dependency_callable.as_ref() != Some(identity) {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "an override realization changed its exact identity".to_owned(),
            ));
        }
        if let Some(emitted) = externals.get(identity) {
            if emitted.target() != target {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an override declaration handle disagrees with its call".to_owned(),
                ));
            }
        }
        return Ok(EmittedDependencyCallable::provider_leaf(target));
    }
    externals
        .get(identity)
        .copied()
        .ok_or(KlibBodyDeclineReason::UnsupportedDeclaration(
            "an override whose declaration handle was not registered",
        ))
}

impl<'s> Linker<'_, 's> {
    /// Whether an earlier unit of the program materialized the class of the member `candidate`:
    /// it published the initialization of each of the class's constructors.
    pub(super) fn class_realized_earlier(&self, candidate: KlibBodyCallable<'s>) -> bool {
        let Some(constructors) = candidate.class_contract().and_then(|class| {
            super::super::class_initialization::initializing_constructors(
                class,
                self.sources.bodies,
            )
        }) else {
            return false;
        };
        !constructors.is_empty()
            && constructors.iter().all(|identity| {
                self.sources
                    .externals
                    .get(identity)
                    .is_some_and(|external| {
                        matches!(
                            external.realization,
                            DependencyExternalRealization::AllocatingConstructor
                                | DependencyExternalRealization::ConstructorInitializer
                        )
                    })
            })
    }

    /// Whether `declaration` is a member with a dispatch receiver of a non-public class of the
    /// same library, which no provider records. An earlier unit installed the class with all its
    /// members and published each under its identity, so a call of one retains the dispatch
    /// operand of its serialized declaration, as a call of any member emitted as part of its
    /// class does.
    pub(super) fn is_published_member(
        &self,
        identity: &KlibDependencyCallable,
        arena: &KlibIrArena,
        declaration: &KlibIrFunction,
        unselected: bool,
    ) -> bool {
        let KlibDeclarationSignature::Public(signature) = &identity.declaration else {
            return false;
        };
        unselected
            && declaration.dispatch_receiver.is_some()
            && self
                .sources
                .bodies
                .module_class_declaring(
                    &identity.module,
                    &crate::metadata::klib_ir::KlibIrSignature::Public(signature.clone()),
                )
                .is_some_and(|(class_arena, class)| {
                    std::ptr::eq(arena, class_arena)
                        && crate::metadata::semantic::declaration_visibility(class.base.flags)
                            != crate::types::Visibility::Public
                })
    }

    /// The member `identity` of a public class this unit installed, which every call in the
    /// unit reaches directly: the class is final, so no override can replace it.
    pub(super) fn installed_member(
        &self,
        ir: &IrFile,
        identity: &KlibDependencyCallable,
    ) -> Result<Option<LinkedCallee>, KlibBodyDeclineReason> {
        let key = installed_identity(identity);
        if !self.local_functions.contains_key(&key) {
            return Ok(None);
        }
        self.linked_installed_member(ir, &key).map(Some)
    }
}

/// The key under which a class installed with all of its members records the member `identity`.
pub(super) fn installed_identity(
    identity: &KlibDependencyCallable,
) -> super::super::same_library_class::LocalIdentity {
    let signature = match &identity.declaration {
        KlibDeclarationSignature::Public(signature) => KlibIrSignature::Public(signature.clone()),
        KlibDeclarationSignature::Accessor(signature) => {
            KlibIrSignature::Accessor(signature.clone())
        }
        KlibDeclarationSignature::FileLocal { file, slot } => KlibIrSignature::FileLocal {
            file: *file,
            slot: *slot,
        },
    };
    super::super::same_library_class::LocalIdentity {
        module: identity.module.clone(),
        signature,
    }
}

/// Whether an override with the signature `implementation` takes the vtable slot of the installed
/// interface member with `declared`: each parameter is the same type once type arguments are
/// erased to their classifiers, and the result is that of the member or one of its subtypes (a
/// covariant override), as `is_subtype` decides. The declarations apply the type parameters of
/// their own classes, which erasure leaves aside as the backends do.
fn overrides_without_bridge(
    is_subtype: &dyn Fn(Ty, Ty) -> bool,
    declared: (&[Ty], Ty),
    implementation: (&[Ty], Ty),
) -> bool {
    fn erased(ty: Ty) -> Ty {
        use crate::types::TyKind;
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let non_null = ty.non_null();
        let erased = match non_null.kind() {
            TyKind::Obj(name, arguments) => {
                let stars = arguments
                    .iter()
                    .map(|_| Ty::star_projection(any))
                    .collect::<Vec<_>>();
                Ty::obj_args_name(name, &stars)
            }
            TyKind::TyParam(..) => non_null.ty_param_bound().map_or(any, erased),
            _ => non_null,
        };
        if ty.is_nullable() {
            Ty::nullable(erased)
        } else {
            erased
        }
    }
    let (declared_params, declared_result) = declared;
    let (implementation_params, implementation_result) = implementation;
    declared_params.len() == implementation_params.len()
        && declared_params
            .iter()
            .zip(implementation_params)
            .all(|(declared, implementation)| erased(*declared) == erased(*implementation))
        && {
            let (declared, implementation) =
                (erased(declared_result), erased(implementation_result));
            declared == implementation || is_subtype(implementation, declared)
        }
}

#[cfg(test)]
mod tests {
    use super::overrides_without_bridge;
    use crate::types::Ty;

    fn applied(classifier: &str, argument: Ty) -> Ty {
        Ty::obj_args(classifier, &[argument])
    }

    fn mutable_iterator_is_an_iterator(sub: Ty, sup: Ty) -> bool {
        let is = |ty: Ty, name: &str| {
            matches!(ty.non_null().kind(),
                crate::types::TyKind::Obj(found, _) if found == crate::types::type_name(name))
        };
        is(sub, "kotlin/collections/MutableIterator") && is(sup, "kotlin/collections/Iterator")
    }

    #[test]
    fn a_covariant_result_over_another_type_argument_takes_the_slot() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let declared = applied("kotlin/collections/Iterator", any);
        let implementation = applied("kotlin/collections/MutableIterator", Ty::String);
        assert!(overrides_without_bridge(
            &mutable_iterator_is_an_iterator,
            (&[], declared),
            (&[], implementation),
        ));
    }

    #[test]
    fn another_parameter_or_an_unrelated_result_needs_a_bridge() {
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let iterator = applied("kotlin/collections/Iterator", any);
        assert!(!overrides_without_bridge(
            &|_, _| false,
            (&[], iterator),
            (&[], applied("kotlin/collections/MutableIterator", any)),
        ));
        assert!(!overrides_without_bridge(
            &|_, _| true,
            (&[Ty::Int], Ty::Unit),
            (&[Ty::String], Ty::Unit),
        ));
    }
}
