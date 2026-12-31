//! Materialized dependency storage and its private initialization frame in this closed unit.

use super::super::function_type_invoke::InvokeImplementation;
use super::super::member_override_abi::MemberSignature;
use super::*;
use crate::fx_hash::HashSet;
use crate::ir::{IrClass, IrCtorArg, IrCtorParameterProvenance, IrExpr, IrField};

/// The field an inner class keeps its outer instance in, after the fields it declares.
pub(in super::super) const OUTER_INSTANCE_FIELD: &str = "this$0";

impl<'a> super::MemberClass<'a> {
    /// The outer instance of the class `header` declares, kept after its declared `fields`.
    pub(super) fn outer_instance(
        header: &super::super::class_headers::ClassMemberHeader<'_, 'a>,
        fields: &[&'a KlibIrField],
    ) -> Option<super::super::same_library_class::OuterInstance<'a>> {
        header
            .outer
            .map(|outer| super::super::same_library_class::OuterInstance {
                symbol: outer.this,
                field: u32::try_from(fields.len()).expect("a field list fits u32"),
            })
    }
}

impl<'u, 's> Linker<'u, 's> {
    pub(super) fn materialize_class(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        selected: KlibBodyCallable<'s>,
    ) -> Result<(), KlibBodyDeclineReason> {
        if self.classes.contains_key(identity) {
            return Ok(());
        }
        let Some(plan) = super::super::class_initialization::plan(
            selected,
            self.sources.bodies,
            self.sources.callees,
        )?
        else {
            return self.materialize_own_delegation(ir, identity, selected);
        };
        self.materialize_plan(ir, identity, plan)
    }

    /// Materialize `class`, an object or an enum class, with its instances, created by its private
    /// primary constructor, which `identity` names. The unit publishes the object's instance, or
    /// the enum's constants, as the class's own file would.
    pub(super) fn materialize_declared_instances(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        class: &'s crate::libraries::KlibBodyClassContract,
    ) -> Result<(), KlibBodyDeclineReason> {
        if self.classes.contains_key(identity) {
            return Ok(());
        }
        if let Some(struct_type) = &class.struct_type {
            return self.materialize_struct_companion(ir, identity, class, struct_type);
        }
        let Some(plan) = super::super::class_initialization::declared_instances_plan(
            class,
            self.sources.bodies,
            self.sources.callees,
        )?
        else {
            return Ok(());
        };
        self.materialize_plan(ir, identity, plan)
    }

    /// The generated companion of a Native interop struct, which its library declares without a
    /// body: Kotlin/Native builds it at link time as `object Companion : CStructVar.Type(size,
    /// align)`, one instance for the whole program. The unit that materializes it owns that
    /// instance; every other unit reads it through the unit's export.
    fn materialize_struct_companion(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        class: &'s crate::libraries::KlibBodyClassContract,
        struct_type: &crate::libraries::CStructVarType,
    ) -> Result<(), KlibBodyDeclineReason> {
        let selected = match self.sources.callees.get(&struct_type.super_constructor) {
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            _ => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an interop struct's type has no unique `CStructVar.Type` constructor"
                        .to_owned(),
                ))
            }
        };
        self.materialize_class(ir, &struct_type.super_constructor, selected)?;
        let constructor = self
            .constructors
            .get(&struct_type.super_constructor)
            .ok_or(KlibBodyDeclineReason::UnsupportedDeclaration(
                "a `CStructVar.Type` without ordinary initialization",
            ))?;
        let supertype = crate::types::type_name(crate::libraries::STRUCT_TYPE);
        let mut declared = IrClass::synthetic(class.classifier);
        declared.is_source_declared = true;
        declared.is_object = true;
        declared.superclass = supertype;
        declared.supertypes = vec![Ty::obj_name(supertype)];
        declared.super_ctor_params = vec![Ty::Long, Ty::Int];
        declared.super_ctor.ordinal = recorded_constructor_ordinal(constructor);
        let size = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Long(struct_type.size)));
        ir.set_logical_type(size, Ty::Long);
        let align = ir.add_expr(IrExpr::Const(crate::ir::IrConst::Int(struct_type.align)));
        ir.set_logical_type(align, Ty::Int);
        declared.super_args = vec![size, align];
        declared.has_primary_ctor = true;
        set_materialized_modality(&mut declared, class.modality);
        let declared = ir.add_class(declared);
        ir.record_declared_class_self_type(class.classifier, Ty::obj_name(class.classifier));
        self.classes.insert(identity.clone(), declared);
        Ok(())
    }

    fn materialize_plan(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        plan: super::super::class_initialization::ClassInitialization<'s, 's>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let classifier = plan.storage.declaration.classifier;
        // Each secondary constructor of a class without a primary one initializes the class this
        // unit already materialized for another of them.
        let existing = ir
            .class_id_by_name(classifier)
            .filter(|class| !plan.primary && self.classes.values().any(|known| known == class));
        if existing.is_none() && ir.class_id_by_name(classifier).is_some() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "different dependency identities claim the same materialized classifier".to_owned(),
            ));
        }
        let header = super::super::function_lowering::initializer_header(&plan.header)?;
        let self_type = super::super::klib_types::semantic_type(
            plan.header.arena,
            &plan.header.types,
            plan.header
                .class
                .this_receiver
                .as_ref()
                .expect("the plan authenticated its receiver")
                .ty,
        )?;
        let retained_initializer = plan
            .superclass
            .as_ref()
            .filter(|call| call.materialized)
            .and_then(|call| self.sources.externals.get(&call.constructor))
            .and_then(|external| external.constructor_initializer_target());
        // A superclass the target lays out itself is constructed by the target from the
        // dependency constructor the delegation selected, as for a source class extending it.
        let represented_superclass = plan
            .superclass
            .as_ref()
            .filter(|call| !call.materialized)
            .and_then(|call| self.sources.callees.reference_target(&call.constructor));
        // A materialized superclass is materialized first, from its own admitted initialization.
        let superclass = match &plan.superclass {
            Some(call) if call.materialized && retained_initializer.is_none() => {
                let selected = match self.sources.callees.get(&call.constructor) {
                    Some(KlibCalleeFact::Selected(callables)) => callables[0],
                    _ => {
                        return Err(KlibBodyDeclineReason::SignatureMismatch(
                            "a superclass constructor has no unique provider declaration"
                                .to_owned(),
                        ))
                    }
                };
                self.materialize_class(ir, &call.constructor, selected)?;
                let class = *self.classes.get(&call.constructor).ok_or(
                    KlibBodyDeclineReason::UnsupportedDeclaration(
                        "a superclass without ordinary initialization",
                    ),
                )?;
                Some(class)
            }
            _ => None,
        };
        let class = match existing {
            Some(class) => class,
            None => self.declare_materialized_class(ir, &plan, &header, self_type)?,
        };
        // A superclass the unit materialized from a secondary constructor is reached through that
        // constructor, not through a primary one it lacks.
        if existing.is_none() && superclass.is_some() {
            if let Some(secondary) = plan
                .superclass
                .as_ref()
                .and_then(|call| self.constructors.get(&call.constructor))
                .and_then(|constructor| constructor.secondary)
            {
                ir.classes[class as usize].super_ctor = crate::ir::IrConstructorTarget {
                    ordinal: u32::try_from(secondary).expect("a constructor ordinal fits u32") + 1,
                    access: crate::ir::IrConstructorAccess::Unrestricted,
                };
            }
        }
        let function = declare_function(ir, &header);
        ir.functions[function as usize].is_static = false;
        ir.functions[function as usize].dispatch_receiver = Some(classifier);
        ir.set_method_visibility(function, crate::types::Visibility::Private);
        let method = u32::try_from(ir.classes[class as usize].methods.len())
            .expect("a method index fits u32");
        ir.classes[class as usize].methods.push(function);
        ir.note_class_method(class, function);
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        ir.set_logical_type(receiver, self_type);
        let args = header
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
            class,
            index: method,
            receiver,
            args,
            type_arguments: Box::default(),
        });
        ir.set_logical_type(initialize, Ty::Unit);
        let secondary = if plan.primary {
            ir.classes[class as usize].init_body = Some(initialize);
            None
        } else {
            let delegate = secondary_delegation(&plan, superclass, self.constructors)?;
            let secondaries = &mut ir.classes[class as usize].secondary_ctors;
            secondaries.push(materialized_secondary(
                plan.header.function,
                plan.header.outer.is_some(),
                &header,
                delegate,
                initialize,
            ));
            Some(secondaries.len() - 1)
        };
        if let Some(target) = retained_initializer.or(represented_superclass) {
            let target = crate::ir::IrExternalConstructorTarget::unresolved(target);
            match secondary {
                Some(ordinal) => {
                    ir.external_secondary_super_constructors.insert(
                        (
                            classifier,
                            u32::try_from(ordinal).expect("a constructor ordinal fits u32"),
                        ),
                        target,
                    );
                }
                None => {
                    ir.external_super_constructors.insert(classifier, target);
                }
            }
        }
        self.classes.insert(identity.clone(), class);
        self.constructors.insert(
            identity.clone(),
            super::MaterializedConstructor {
                initializer: function,
                secondary,
            },
        );
        let member = super::MemberClass {
            class,
            declaring: &plan.header.class.base.symbol,
            fields: plan.field_declarations.clone(),
            properties: super::super::class_storage::backed_properties(&plan.header.class.members),
            contract: plan.header.contract,
            outer: super::MemberClass::outer_instance(&plan.header, &plan.field_declarations),
            enclosing: self.enclosing_storage(ir, &plan.header),
        };
        // An enum's constants are its instances: the arguments each passes to the constructor
        // are lowered in the enum's own initialization frame.
        if plan.header.contract.kind == crate::libraries::TypeKind::Enum {
            self.queue_enum_entry_arguments(class, identity, &plan, function);
            // Its synthetic `entries` body calls the checked `enumEntries` with its `values()`,
            // an edge the unit lowers as any body's call, so the enum's entries are built by the
            // unit's own factory.
            let factory =
                super::super::class_initialization::entries_factory(&plan, self.sources.callees);
            if let Some(KlibDeclarationSignature::Public(factory)) =
                factory.map(|factory| &factory.declaration)
            {
                self.link(ir, factory)?;
            }
        }
        if existing.is_none() {
            for function in &plan.dispatched {
                self.declare_dispatched(ir, member.clone(), plan.header.arena, function)?;
            }
            self.declare_inherited_implementations(
                ir,
                class,
                plan.header.contract,
                plan.header.arena,
                plan.header.class,
            )?;
        }
        let storage_accessors = if existing.is_none() {
            plan.storage_accessors.clone()
        } else {
            Vec::new()
        };
        let (contract, arena) = (plan.header.contract, plan.header.arena);
        // The initialization reads the class's private members as its members do.
        self.pending.push_back(PendingBody {
            identity: identity.clone(),
            arena: plan.header.arena,
            symbol: &plan.header.function.base.symbol,
            statements: &[],
            header,
            function,
            initialization: Some((class, super::PendingInitialization::Class(Box::new(plan)))),
            value_member: Some(member),
            local_body: None,
            static_initialization: None,
            constructor_instance: None,
            abstract_slot: false,
        });
        for function in storage_accessors {
            self.declare_storage_accessor(ir, &contract.module, arena, function)?;
        }
        Ok(())
    }

    /// Declare a default accessor of storage the class being materialized owns, as a call of it
    /// would: a later unit calls its export rather than materializing the class again.
    fn declare_storage_accessor(
        &mut self,
        ir: &mut IrFile,
        module: &str,
        arena: &'s KlibIrArena,
        function: &'s KlibIrFunction,
    ) -> Result<(), KlibBodyDeclineReason> {
        let signature = crate::klib_libraries::member_signature(&function.base.symbol.signature)
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a storage accessor is not a member".to_owned(),
                )
            })?;
        let KlibCalleeOrigin::Exact(identity) =
            self.sources.bodies.linked_origin(module, &signature)
        else {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a storage accessor has no exact producer".to_owned(),
            ));
        };
        // An accessor the target realizes itself, or an earlier unit already exported, is linked
        // as that external edge; the class's storage does not re-emit it.
        if self.sources.externals.contains_key(&identity) {
            return Ok(());
        }
        // An accessor the program's closure never selected has no caller to export it to.
        let selected = match self.sources.callees.get(&identity) {
            Some(KlibCalleeFact::Selected(callables)) => callables[0],
            None => return Ok(()),
            Some(KlibCalleeFact::Ambiguous) => {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a storage accessor has no unique provider declaration".to_owned(),
                ))
            }
        };
        self.declare(ir, &identity, Some(selected), arena, function)?;
        Ok(())
    }

    /// A secondary constructor delegating to another constructor of its class: the delegation's
    /// target, materialized first, reaches the primary constructor that materializes the class,
    /// and the class gains a secondary constructor that delegates to the target with the
    /// delegation's arguments, then runs a private function holding the secondary constructor's
    /// own statements. A class whose primary initialization is not admitted keeps its target
    /// boundary.
    fn materialize_own_delegation(
        &mut self,
        ir: &mut IrFile,
        identity: &KlibDependencyCallable,
        selected: KlibBodyCallable<'s>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let Some(delegation) = super::super::class_initialization::own_delegation(
            selected,
            self.sources.bodies,
            self.sources.callees,
        )?
        else {
            return Ok(());
        };
        if let Some(selected) = delegation.target_selected {
            self.materialize_class(ir, &delegation.target, selected)?;
        } else {
            self.materialize_declared_instances(
                ir,
                &delegation.target,
                delegation.header.contract,
            )?;
        }
        let class = *self.classes.get(&delegation.target).ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "an admitted delegation target materialized no class".to_owned(),
            )
        })?;
        let fields = delegation
            .header
            .class
            .members
            .iter()
            .filter_map(super::super::class_storage::member_field)
            .collect::<Vec<_>>();
        let outer = super::MemberClass::outer_instance(&delegation.header, &fields);
        if fields.len() + usize::from(outer.is_some()) != ir.classes[class as usize].fields.len() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a secondary constructor's class declares other fields than its materialized class"
                    .to_owned(),
            ));
        }
        let classifier = delegation.header.contract.classifier;
        let header = super::super::function_lowering::initializer_header(&delegation.header)?;
        let self_type = ir.declared_class_self_type(classifier).ok_or_else(|| {
            KlibBodyDeclineReason::SignatureMismatch(
                "a materialized class has no declared self type".to_owned(),
            )
        })?;
        let (function, run) = secondary_initializer(ir, class, self_type, &header);
        // The target is the primary constructor, or the materialized secondary one at its place.
        let delegate = match self
            .constructors
            .get(&delegation.target)
            .and_then(|constructor| constructor.secondary)
        {
            Some(secondary) => crate::ir::CtorDelegateTarget::This {
                target_params: ir.classes[class as usize].secondary_ctors[secondary]
                    .params
                    .clone(),
                target: crate::ir::IrConstructorTarget {
                    ordinal: u32::try_from(secondary + 1).expect("a constructor ordinal fits u32"),
                    access: crate::ir::IrConstructorAccess::Unrestricted,
                },
                default_masks: Vec::new(),
            },
            // A delegation passes the class's constructor prefix, an inner class's outer
            // instance, on by itself; its parameters are the target's own.
            None => crate::ir::CtorDelegateTarget::This {
                target_params: ir.classes[class as usize]
                    .ctor_args
                    .iter()
                    .skip(ir.classes[class as usize].constructor_prefix_count as usize)
                    .map(|parameter| parameter.ty)
                    .collect(),
                target: crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
                default_masks: Vec::new(),
            },
        };
        let secondaries = &mut ir.classes[class as usize].secondary_ctors;
        secondaries.push(materialized_secondary(
            delegation.header.function,
            delegation.header.outer.is_some(),
            &header,
            delegate,
            run,
        ));
        let secondary = secondaries.len() - 1;
        self.classes.insert(identity.clone(), class);
        self.constructors.insert(
            identity.clone(),
            super::MaterializedConstructor {
                initializer: function,
                secondary: Some(secondary),
            },
        );
        self.pending.push_back(PendingBody {
            identity: identity.clone(),
            arena: delegation.header.arena,
            symbol: &delegation.header.function.base.symbol,
            statements: delegation.statements,
            header,
            function,
            initialization: Some((
                class,
                super::PendingInitialization::OwnDelegation {
                    secondary,
                    arguments: delegation.arguments,
                    prefix: delegation.prefix,
                },
            )),
            value_member: Some(super::MemberClass {
                class,
                declaring: &delegation.header.class.base.symbol,
                fields,
                properties: super::super::class_storage::backed_properties(
                    &delegation.header.class.members,
                ),
                contract: delegation.header.contract,
                outer,
                enclosing: None,
            }),
            local_body: None,
            static_initialization: None,
            constructor_instance: None,
            abstract_slot: false,
        });
        Ok(())
    }

    /// The class `plan` initializes, with its storage and its primary constructor's parameters
    /// when it has one.
    fn declare_materialized_class(
        &self,
        ir: &mut IrFile,
        plan: &super::super::class_initialization::ClassInitialization<'s, 's>,
        header: &super::super::function_lowering::FunctionHeader,
        self_type: Ty,
    ) -> Result<crate::ir::ClassId, KlibBodyDeclineReason> {
        let classifier = plan.storage.declaration.classifier;
        let mut class = IrClass::synthetic(classifier);
        class.is_source_declared = true;
        class.is_object = plan.header.contract.kind == crate::libraries::TypeKind::Object;
        class.is_annotation = plan.header.contract.kind == crate::libraries::TypeKind::Annotation;
        if plan.header.contract.kind == crate::libraries::TypeKind::Enum {
            class.is_enum = true;
            class.declaration_name = Some(super::super::klib_types::classifier_declaration(
                &plan.header.contract.signature,
            )?);
            class.enum_entries = super::enum_materialization::declared_entries(plan);
        }
        if class.is_object {
            class.applied_annotations =
                super::super::object_instances::instance_annotations(plan.header.class);
        }
        class.supertypes.clone_from(&plan.supertypes);
        set_materialized_modality(&mut class, plan.header.contract.modality);
        if let Some(call) = &plan.superclass {
            class.superclass = call.owner;
            class.super_ctor_params.clone_from(&call.params);
            // The superclass constructor was materialized before this class. Its place is the one
            // that materialization recorded, including a secondary of a class with no primary.
            if let Some(constructor) = self.constructors.get(&call.constructor) {
                class.super_ctor.ordinal = recorded_constructor_ordinal(constructor);
            }
        }
        let parameters = &plan.header.contract.parameters;
        for (formal, bounds) in parameters.formals.iter().zip(&parameters.bounds) {
            let crate::types::TyKind::TyParam(identity, _) = formal.kind() else {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a materialized class parameter has no declared formal identity".to_owned(),
                ));
            };
            let identity = identity.as_str().to_owned();
            class.type_params.push(identity.clone());
            class
                .type_param_bounds
                .extend(bounds.iter().map(|bound| (identity.clone(), *bound)));
        }
        class.fields = plan
            .storage
            .fields
            .iter()
            .map(|field| {
                IrField::new(field.name.clone(), field.ty)
                    .with_is_final(field.final_)
                    .with_is_private(field.private)
            })
            .collect();
        // An inner class stores the outer instance its constructor receives first in a field after
        // its own, before the superclass constructor runs.
        let outer = plan.header.outer.map(|outer| {
            let field = u32::try_from(class.fields.len()).expect("a field list fits u32");
            class
                .fields
                .push(IrField::new(OUTER_INSTANCE_FIELD.to_owned(), outer.ty).with_is_final(true));
            class.is_inner_class = true;
            class.constructor_prefix_count = 1;
            class.pre_super_param_fields.push((0, field));
            (outer.ty, field)
        });
        // A class without a primary constructor is built by its secondary constructors alone.
        class.has_primary_ctor = plan.primary;
        let values = &header.params()[usize::from(outer.is_some())..];
        class.ctor_args = outer
            .filter(|_| plan.primary)
            .map(|(ty, field)| IrCtorArg {
                name: None,
                context_kind: crate::types::ContextParameterKind::None,
                ty,
                declared_ty: None,
                is_field: true,
                field_index: Some(field),
                has_default: false,
                is_vararg: false,
                type_param: None,
                check: None,
                anonymous_super_forward: None,
                capture: None,
                provenance: IrCtorParameterProvenance::EnclosingInstance,
                capture_identity: None,
            })
            .into_iter()
            .collect();
        class.ctor_args.extend(
            plan.header
                .function
                .regular_parameters
                .iter()
                .filter(|_| plan.primary)
                .zip(values)
                .map(|(parameter, ty)| IrCtorArg {
                    name: Some(parameter.name.clone()),
                    context_kind: crate::types::ContextParameterKind::None,
                    ty: *ty,
                    declared_ty: Some(*ty),
                    is_field: false,
                    field_index: None,
                    has_default: false,
                    is_vararg: false,
                    type_param: None,
                    check: None,
                    anonymous_super_forward: None,
                    capture: None,
                    provenance: IrCtorParameterProvenance::Value,
                    capture_identity: None,
                }),
        );
        // The initialization frame stores actual fields explicitly. Its plain value parameters
        // describe constructor arity, not leading constructor-backed storage.
        class.ctor_param_count = 0;
        class.explicit_param_stores = true;
        let class = ir.add_class(class);
        ir.record_declared_class_self_type(classifier, self_type);
        Ok(class)
    }

    /// The class a member's body reads its receiver through. A final ordinary class is the one
    /// its primary constructor materializes. A value class is materialized here with its one
    /// backing field; its representation, the value itself wherever the target carries it
    /// unboxed, is the target's, and the class records only the declaration's storage.
    pub(super) fn materialize_member_class(
        &mut self,
        ir: &mut IrFile,
        selected: KlibBodyCallable<'s>,
    ) -> Result<super::MemberClass<'s>, KlibBodyDeclineReason> {
        let header = super::super::class_headers::authenticate(selected, self.sources.bodies)?;
        self.materialize_header_class(ir, &header)
    }

    /// The class a member's authenticated `header` describes: an ordinary class materialized from
    /// its initializing constructors, or a value class from its one backing field. A private
    /// member reaches this through its own authentication, and the class is the same as a
    /// public member's.
    pub(super) fn materialize_header_class(
        &mut self,
        ir: &mut IrFile,
        header: &super::super::class_headers::ClassMemberHeader<'s, 's>,
    ) -> Result<super::MemberClass<'s>, KlibBodyDeclineReason> {
        let contract = header.contract;
        if contract.is_builtin_type() {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "a member of a builtin type",
            ));
        }
        if !contract.is_value {
            return self.materialize_ordinary_member_class(ir, header);
        }
        if !contract.is_value || header.class.value_class_representation.is_none() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a value class member's class is not a serialized value class".to_owned(),
            ));
        }
        let mut identities = HashSet::default();
        let mut fields = header
            .class
            .members
            .iter()
            .filter_map(super::super::class_storage::member_field);
        let (Some(field), None) = (fields.next(), fields.next()) else {
            return Err(KlibBodyDeclineReason::UnsupportedDeclaration(
                "a value class without exactly one backing field",
            ));
        };
        let stored = super::super::class_storage::declared_field(header, field, &mut identities)?;
        let identity = KlibDependencyCallable {
            module: contract.module.clone(),
            declaration: KlibDeclarationSignature::Public(contract.signature.clone()),
        };
        if let Some(&class) = self.classes.get(&identity) {
            return Ok(super::MemberClass {
                class,
                declaring: &header.class.base.symbol,
                fields: vec![field],
                properties: super::super::class_storage::backed_properties(&header.class.members),
                contract,
                outer: None,
                enclosing: None,
            });
        }
        let classifier = contract.classifier;
        if ir.class_id_by_name(classifier).is_some() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "different dependency identities claim the same materialized classifier".to_owned(),
            ));
        }
        let mut class = IrClass::synthetic(classifier);
        class.declaration_name = Some(super::super::klib_types::classifier_declaration(
            &contract.signature,
        )?);
        class.is_value = true;
        class.type_params = header.formals.clone();
        class.fields = vec![IrField::new(stored.name.clone(), stored.ty)
            .with_is_final(stored.final_)
            .with_is_private(stored.private)];
        class.properties = vec![crate::ir::IrProperty::stored_value(
            stored.name,
            stored.ty,
            0,
        )];
        class.ctor_param_count = 1;
        // A box's construction stores its value, which the value was validated as when it was
        // made: the class runs no initialization of its own.
        class.ctor_args = vec![IrCtorArg {
            name: Some(class.fields[0].name.clone()),
            context_kind: crate::types::ContextParameterKind::None,
            ty: stored.ty,
            declared_ty: Some(stored.ty),
            is_field: true,
            field_index: Some(0),
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: IrCtorParameterProvenance::Value,
            capture_identity: None,
        }];
        let self_type = super::super::klib_types::semantic_type(
            header.arena,
            &header.types,
            header
                .class
                .this_receiver
                .as_ref()
                .ok_or_else(|| {
                    KlibBodyDeclineReason::SignatureMismatch(
                        "a value class header has no receiver".to_owned(),
                    )
                })?
                .ty,
        )?;
        let class = ir.add_class(class);
        ir.record_declared_class_self_type(classifier, self_type);
        self.classes.insert(identity, class);
        let member = super::MemberClass {
            class,
            declaring: &header.class.base.symbol,
            fields: vec![field],
            properties: super::super::class_storage::backed_properties(&header.class.members),
            contract,
            outer: None,
            enclosing: None,
        };
        // A boxed instance dispatches to the class's overrides, as an ordinary class's does: each
        // one the program's closure selected, with every declaration it overrides. An override
        // left out keeps its slot unrealized, which a call reaching it declines on.
        let realized_earlier = self.realized_classes.contains(&classifier);
        for function in value_class_overrides(header) {
            if self.selects_override(&contract.module, function) {
                self.declare_dispatched(ir, member.clone(), header.arena, function)?;
            }
        }
        // The unit materializing a value class owns its box construction, exported under the
        // primary constructor's identity: a later unit, or a body common preparation adds to this
        // one, constructs a box through that export instead of materializing the class again.
        if let Some(primary) = contract
            .primary_constructor
            .as_ref()
            .filter(|_| !realized_earlier)
        {
            let constructor = KlibDependencyCallable {
                module: contract.module.clone(),
                declaration: KlibDeclarationSignature::Public(primary.clone()),
            };
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.functions.entry(constructor)
            {
                let entry = ir
                    .add_construction_entry(class, None)
                    .map(|entry| entry.function)
                    .ok_or(KlibBodyDeclineReason::SignatureMismatch(
                        "a value class box without its checked self type".to_owned(),
                    ))?;
                slot.insert(entry);
            }
        }
        Ok(member)
    }

    /// The allocating entry for a value class constructor. A primary entry
    /// stores its carrier, while a secondary runs its checked delegation and body.
    pub(super) fn materialize_value_constructor(
        &mut self,
        ir: &mut IrFile,
        selected: KlibBodyCallable<'s>,
    ) -> Result<FunId, KlibBodyDeclineReason> {
        let member = self.materialize_member_class(ir, selected)?;
        let is_primary = member
            .contract
            .primary_constructor
            .as_ref()
            .map(|primary| KlibDeclarationSignature::Public(primary.clone()))
            .as_ref()
            == Some(&selected.identity().declaration);
        if !is_primary {
            return match self.functions.get(selected.identity()) {
                Some(&entry) => Ok(entry),
                None => self.materialize_value_delegation(ir, selected, member),
            };
        }
        // The primary entry has two creators: the class's own materialization, which exports it
        // under the constructor's identity, and this call. Either way its defaults are published
        // here, once: an entry that carries parameter facts has had them published.
        let entry = match self.functions.get(selected.identity()) {
            Some(&entry) => entry,
            None => {
                let entry = ir
                    .add_construction_entry(member.class, None)
                    .map(|entry| entry.function)
                    .ok_or(KlibBodyDeclineReason::SignatureMismatch(
                        "a value class box without its checked self type".to_owned(),
                    ))?;
                self.functions.insert(selected.identity().clone(), entry);
                entry
            }
        };
        if ir.facts(entry).params.is_none() {
            self.publish_primary_defaults(ir, selected, entry, member)?;
        }
        Ok(entry)
    }

    /// The primary constructor's parameter defaults, published on its construction `entry` for the
    /// shared default-argument lowering: a call that omits an argument calls the entry as a
    /// function with defaults. Only the defaults lower, in the entry's frame; its body is the box
    /// construction. A constructor that declares no default publishes nothing.
    fn publish_primary_defaults(
        &mut self,
        ir: &mut IrFile,
        selected: KlibBodyCallable<'s>,
        entry: FunId,
        member: super::MemberClass<'s>,
    ) -> Result<(), KlibBodyDeclineReason> {
        let (arena, function) = self
            .sources
            .bodies
            .function(selected.identity())
            .ok_or(KlibBodyDeclineReason::Unjoined)?;
        if !function
            .regular_parameters
            .iter()
            .any(|parameter| parameter.default_value.is_some())
        {
            return Ok(());
        }
        let class = super::super::class_headers::authenticate(selected, self.sources.bodies)?;
        let header = super::super::function_lowering::constructor_template_header(&class)?;
        ir.facts_mut(entry).params = Some(crate::ir::FnParamInfo::identities(
            header.identities().to_vec(),
        ));
        self.pending.push_back(PendingBody {
            identity: selected.identity().clone(),
            arena,
            symbol: &function.base.symbol,
            statements: &[],
            header,
            function: entry,
            initialization: None,
            value_member: Some(member),
            local_body: None,
            static_initialization: None,
            constructor_instance: None,
            abstract_slot: true,
        });
        Ok(())
    }

    fn materialize_value_delegation(
        &mut self,
        ir: &mut IrFile,
        selected: KlibBodyCallable<'s>,
        member: super::MemberClass<'s>,
    ) -> Result<FunId, KlibBodyDeclineReason> {
        let delegation = super::super::class_initialization::own_delegation(
            selected,
            self.sources.bodies,
            self.sources.callees,
        )?
        .ok_or(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a value constructor without admitted same-class delegation",
        ))?;
        let class = &delegation.header;
        let this = &class
            .class
            .this_receiver
            .as_ref()
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a value class constructor has no instance receiver".to_owned(),
                )
            })?
            .base
            .symbol;
        let Some(KlibIrBody::Block(statements)) = &class.function.body else {
            unreachable!("an authenticated secondary constructor has a body");
        };
        let header = super::super::function_lowering::constructor_template_header(class)?;
        let function = super::super::function_lowering::declare_function(ir, &header);
        self.functions.insert(selected.identity().clone(), function);
        self.pending.push_back(PendingBody {
            identity: selected.identity().clone(),
            arena: class.arena,
            symbol: &class.function.base.symbol,
            statements,
            header,
            function,
            initialization: None,
            value_member: Some(member),
            local_body: None,
            static_initialization: None,
            constructor_instance: Some(this),
            abstract_slot: false,
        });
        Ok(function)
    }

    /// The class a member of the final ordinary class `header` declares belongs to: the class
    /// the constructors that initialize it materialize, which created every instance the member
    /// is called on.
    pub(super) fn materialize_ordinary_member_class(
        &mut self,
        ir: &mut IrFile,
        header: &super::super::class_headers::ClassMemberHeader<'s, 's>,
    ) -> Result<super::MemberClass<'s>, KlibBodyDeclineReason> {
        let contract = header.contract;
        let class = if self.adds_members_to_realized_classes
            && contract.kind != crate::libraries::TypeKind::Enum
            && self.realized_classes.contains(&contract.classifier)
        {
            // The class's one owner is an earlier unit: this unit adds a final member of it, so
            // it declares only the facts that member reads.
            self.declare_earlier_unit_class(ir, header)?
        } else if contract.declares_instances() {
            // An object's instance, or an enum's constant, is one its own private constructor
            // created.
            let primary = contract.primary_constructor.as_ref().ok_or(
                KlibBodyDeclineReason::UnsupportedDeclaration(
                    "an object or enum member without a primary constructor",
                ),
            )?;
            let identity = KlibDependencyCallable {
                module: contract.module.clone(),
                declaration: KlibDeclarationSignature::Public(primary.clone()),
            };
            self.materialize_declared_instances(ir, &identity, contract)?;
            *self
                .classes
                .get(&identity)
                .ok_or(KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a member of an object or enum without admitted initialization",
                ))?
        } else {
            self.materialize_initializing_constructors(ir, contract)?
        };
        let fields = header
            .class
            .members
            .iter()
            .filter_map(super::super::class_storage::member_field)
            .collect::<Vec<_>>();
        let outer = super::MemberClass::outer_instance(header, &fields);
        if fields.len() + usize::from(outer.is_some()) != ir.classes[class as usize].fields.len() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a class member's declared fields disagree with its materialized class".to_owned(),
            ));
        }
        let enclosing = self.enclosing_storage(ir, header);
        Ok(super::MemberClass {
            class,
            declaring: &header.class.base.symbol,
            fields,
            properties: super::super::class_storage::backed_properties(&header.class.members),
            contract,
            outer,
            enclosing,
        })
    }

    /// The storage of the class holding the instance of the inner class `header` declares, which
    /// a body of the inner class designates fields of through an atomic reference, once that
    /// class is materialized.
    fn enclosing_storage(
        &self,
        ir: &IrFile,
        header: &super::super::class_headers::ClassMemberHeader<'s, 's>,
    ) -> Option<super::super::body_lowering::EnclosingStorage<'s>> {
        let outer = header.outer?;
        let owner = header.contract.classifier.nested_owner()?;
        let (_, declaration) = header
            .bodies
            .class_header(
                &header.contract.module,
                &crate::metadata::id_signature::KlibPublicIdSignature::classifier(owner),
            )
            .ok()??;
        super::super::body_lowering::EnclosingStorage::of(ir, owner, declaration, outer.ty)
    }

    /// The class an earlier unit owns, declared here for the final members this unit adds to it:
    /// its fields, type parameters, supertypes and modality, with no constructor, initializer or
    /// dispatch table, which stay with the unit that owns it.
    fn declare_earlier_unit_class(
        &self,
        ir: &mut IrFile,
        header: &super::super::class_headers::ClassMemberHeader<'s, 's>,
    ) -> Result<crate::ir::ClassId, KlibBodyDeclineReason> {
        let contract = header.contract;
        let classifier = contract.classifier;
        if let Some(class) = ir.class_id_by_name(classifier) {
            return Ok(class);
        }
        let mut class = IrClass::synthetic(classifier);
        class.ownership = crate::ir::ClassOwnership::EarlierUnit;
        class.is_source_declared = true;
        class.is_object = contract.kind == crate::libraries::TypeKind::Object;
        class.supertypes = header
            .class
            .supertypes
            .iter()
            .map(|&supertype| {
                super::super::klib_types::semantic_type(header.arena, &header.types, supertype)
            })
            .collect::<Result<Vec<_>, _>>()?;
        set_materialized_modality(&mut class, contract.modality);
        class.declaration_name = Some(super::super::klib_types::classifier_declaration(
            &contract.signature,
        )?);
        let parameters = &contract.parameters;
        for (formal, bounds) in parameters.formals.iter().zip(&parameters.bounds) {
            let crate::types::TyKind::TyParam(identity, _) = formal.kind() else {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a class parameter has no declared formal identity".to_owned(),
                ));
            };
            let identity = identity.as_str().to_owned();
            class.type_params.push(identity.clone());
            class
                .type_param_bounds
                .extend(bounds.iter().map(|bound| (identity.clone(), *bound)));
        }
        let mut identities = HashSet::default();
        class.fields = header
            .class
            .members
            .iter()
            .filter_map(super::super::class_storage::member_field)
            .map(|field| {
                super::super::class_storage::declared_field(header, field, &mut identities).map(
                    |stored| {
                        IrField::new(stored.name.clone(), stored.ty)
                            .with_is_final(stored.final_)
                            .with_is_private(stored.private)
                    },
                )
            })
            .collect::<Result<_, _>>()?;
        if let Some(outer) = header.outer {
            class
                .fields
                .push(IrField::new(OUTER_INSTANCE_FIELD.to_owned(), outer.ty).with_is_final(true));
            class.is_inner_class = true;
        }
        let self_type = contract.self_type();
        let class = ir.add_class(class);
        ir.record_declared_class_self_type(classifier, self_type);
        Ok(class)
    }

    /// The class every public initializing constructor of the ordinary class `contract`
    /// materializes.
    fn materialize_initializing_constructors(
        &mut self,
        ir: &mut IrFile,
        contract: &'s crate::libraries::KlibBodyClassContract,
    ) -> Result<crate::ir::ClassId, KlibBodyDeclineReason> {
        let constructors = super::super::class_initialization::initializing_constructors(
            contract,
            self.sources.bodies,
        )
        .filter(|constructors| !constructors.is_empty())
        .ok_or(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a class member without public initializing constructors",
        ))?;
        let mut class = None;
        for identity in &constructors {
            let constructor = match self.sources.callees.get(identity) {
                Some(KlibCalleeFact::Selected(callables)) => callables[0],
                // A class without a primary constructor lists each initializing constructor; one
                // the program's closure never reaches is called by nothing, so it is not laid out.
                None => continue,
                _ => {
                    return Err(KlibBodyDeclineReason::SignatureMismatch(
                        "a class member's constructor has no unique provider declaration"
                            .to_owned(),
                    ))
                }
            };
            self.materialize_class(ir, identity, constructor)?;
            let materialized = *self.classes.get(identity).ok_or(
                KlibBodyDeclineReason::UnsupportedDeclaration(
                    "a member of a class without ordinary initialization",
                ),
            )?;
            if class.is_some_and(|class| class != materialized) {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "a class's constructors materialize different classes".to_owned(),
                ));
            }
            class = Some(materialized);
        }
        class.ok_or(KlibBodyDeclineReason::UnsupportedDeclaration(
            "a class member whose constructors the program never reaches",
        ))
    }

    /// Whether this unit emits the override `function` of a class of `module`: the program's
    /// closure selected it and every declaration it overrides, each by one exact provider
    /// declaration, and no earlier unit already exported it. An override an earlier unit emitted
    /// is a retained export, which the closure does not walk again, so lowering its body here
    /// would reach declarations this unit never selected.
    fn selects_override(&self, module: &str, function: &KlibIrFunction) -> bool {
        let selected = |identity: &KlibDependencyCallable| {
            matches!(
                self.sources.callees.get(identity),
                Some(KlibCalleeFact::Selected(_))
            ) && self.sources.callees.reference_target(identity).is_some()
        };
        let Some(signature) =
            crate::klib_libraries::member_signature(&function.base.symbol.signature)
        else {
            return false;
        };
        let KlibCalleeOrigin::Exact(identity) =
            self.sources.bodies.linked_origin(module, &signature)
        else {
            return false;
        };
        !self.sources.externals.contains_key(&identity)
            && selected(&identity)
            && function.overridden.iter().all(|symbol| {
                crate::klib_libraries::member_signature(&symbol.signature)
                    .and_then(|signature| {
                        self.sources
                            .bodies
                            .overridden_closure(module, &signature)
                            .ok()
                    })
                    .is_some_and(|declarations| declarations.iter().all(selected))
            })
    }

    /// Record, for each member the materialized class `class` inherits without overriding it,
    /// the interface declarations it implements with the inherited body: `AbstractList`
    /// implements `List.contains` with `AbstractCollection.contains`. The edge names the
    /// inherited method this unit already declared, so dispatch through the interface reaches
    /// the receiver's most derived override of it.
    fn declare_inherited_implementations(
        &mut self,
        ir: &mut IrFile,
        class: crate::ir::ClassId,
        contract: &crate::libraries::KlibBodyClassContract,
        arena: &KlibIrArena,
        declaration: &crate::metadata::klib_ir::tree::KlibIrClass,
    ) -> Result<(), KlibBodyDeclineReason> {
        let module = &contract.module;
        let owner = ir.classes[class as usize].fq_name;
        let inherited = self
            .sources
            .bodies
            .inherited_implementations(module, arena, declaration)
            .map_err(|reason| KlibBodyDeclineReason::SignatureMismatch(reason.to_owned()))?;
        for (body, implemented) in &inherited {
            // The inherited body belongs to a superclass this unit materialized; its member may
            // not be declared yet when no body calls it (`Itr.remove` under `KeysItr`).
            let from_class = matches!(
                self.sources.bodies.member_owner(body),
                crate::klib_libraries::LocatedMember::One { class, .. }
                    if crate::metadata::semantic::class_kind(class.base.flags)
                        == crate::libraries::TypeKind::Class
            );
            // An interface default is declared with the class only when a call reaches it; one
            // nothing calls has no frozen declaration, and nothing dispatches to it.
            let reached_default = !from_class && self.sources.callees.is_object_default(body);
            if (from_class || reached_default) && self.declared_member(body).is_none() {
                if let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(body) {
                    let selected = callables[0];
                    // A superclass an earlier unit realized keeps its members there: this unit's
                    // class inherits them from that class, and the edge names the earlier unit's
                    // member by its frozen declaration.
                    if self.class_realized_earlier(selected) {
                        self.record_inherited_implementation(
                            ir,
                            owner,
                            body,
                            Some(selected),
                            implemented,
                        )?;
                        continue;
                    }
                    let (arena, function) =
                        self.sources.bodies.function(body).ok_or_else(|| {
                            KlibBodyDeclineReason::SignatureMismatch(
                                "an inherited body has no serialized declaration".to_owned(),
                            )
                        })?;
                    self.declare(ir, body, Some(selected), arena, function)?;
                }
            }
            self.record_inherited_implementation(ir, owner, body, None, implemented)?;
        }
        Ok(())
    }

    /// Record that the class `owner`, private to its library, implements `implemented` with the
    /// inherited member `body`, declaring `body` first when this unit has not: no other unit
    /// exports the class, so an interface default only dispatch reaches is declared here.
    pub(super) fn declare_inherited_implementation(
        &mut self,
        ir: &mut IrFile,
        owner: crate::types::TypeName,
        body: &KlibDependencyCallable,
        implemented: &[KlibDependencyCallable],
    ) -> Result<(), KlibBodyDeclineReason> {
        if self.declared_member(body).is_none() {
            // An interface default nothing dispatches to is left out: neither a source call
            // through a declaration it implements selected it, nor a walked body released it. A
            // header the closure only holds as declaration evidence selects nothing.
            if self.sources.bodies.is_interface_default(body)
                && !self.sources.callees.is_selected(body)
                && !self.sources.callees.is_object_default(body)
            {
                return Ok(());
            }
            // The class carries the body however dispatch reaches it, so a body the closure did
            // not select uniquely declines rather than leaving the slot without an implementation.
            let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(body) else {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an inherited implementation has no unique provider declaration".to_owned(),
                ));
            };
            let selected = callables[0];
            let (arena, function) = self.sources.bodies.function(body).ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an inherited body has no serialized declaration".to_owned(),
                )
            })?;
            self.declare(ir, body, Some(selected), arena, function)?;
        }
        self.record_inherited_implementation(ir, owner, body, None, implemented)
    }

    /// The method this unit declared for the member `body`: a member of a class it materialized,
    /// or of a same-library class it installed.
    fn declared_member(&self, body: &KlibDependencyCallable) -> Option<FunId> {
        if let Some(&function) = self.functions.get(body) {
            return Some(function);
        }
        let signature = match &body.declaration {
            KlibDeclarationSignature::Public(signature) => {
                KlibIrSignature::Public(signature.clone())
            }
            KlibDeclarationSignature::Accessor(signature) => {
                KlibIrSignature::Accessor(signature.clone())
            }
            KlibDeclarationSignature::FileLocal { file, slot } => KlibIrSignature::FileLocal {
                file: *file,
                slot: *slot,
            },
        };
        self.local_functions
            .get(&super::super::same_library_class::LocalIdentity {
                module: body.module.clone(),
                signature,
            })
            .map(|local| local.function)
    }

    /// Record that `owner` implements each interface declaration of `implemented` with the
    /// inherited member `body`, unless an edge already names that declaration. A body this unit
    /// did not declare, or a declaration with no registered provider handle, records nothing.
    pub(super) fn record_inherited_implementation(
        &self,
        ir: &mut IrFile,
        owner: crate::types::TypeName,
        body: &KlibDependencyCallable,
        realized: Option<KlibBodyCallable<'s>>,
        implemented: &[KlibDependencyCallable],
    ) -> Result<(), KlibBodyDeclineReason> {
        // The implementation's own method when this unit declared it, and otherwise the
        // declaration the earlier unit exported (`realized`), which the edge names by callable.
        let (method, name, params, result, parameter_identities, suspend) = match realized {
            None => {
                let Some(method) = self.declared_member(body) else {
                    return Ok(());
                };
                let function = &ir.functions[method as usize];
                let identities = match self.sources.callees.get(body) {
                    Some(KlibCalleeFact::Selected(callables))
                        if callables[0].compiled_parameters().is_some() =>
                    {
                        MemberSignature::selected(callables[0], self.sources.bodies)?.identities
                    }
                    _ => Vec::new(),
                };
                (
                    Some(method),
                    function.name.clone(),
                    function.params.clone(),
                    function.ret,
                    identities,
                    ir.suspend_funs.contains(&method),
                )
            }
            Some(selected) => {
                let signature = MemberSignature::selected(selected, self.sources.bodies)?;
                (
                    None,
                    selected.name().to_owned(),
                    signature.params,
                    signature.ret,
                    signature.identities,
                    selected
                        .declaration_modifiers()
                        .is_some_and(|flags| flags.is_suspend()),
                )
            }
        };
        for declared in implemented {
            let Some(KlibCalleeFact::Selected(callables)) = self.sources.callees.get(declared)
            else {
                continue;
            };
            let overridden_declaration = callables[0];
            if !overridden_declaration
                .class_contract()
                .is_some_and(|class| class.kind == crate::libraries::TypeKind::Interface)
            {
                continue;
            }
            let Some(crate::types::SemanticCallableOwner::Classifier(interface)) =
                overridden_declaration.declaration_owner()
            else {
                continue;
            };
            // The declaration's provider handle, which a source call of it selects even when no
            // body of the closure calls it (`ListIterator.next` on a list iterator inheriting
            // `next` from its superclass), as an own override's edge names it.
            let target = match super::local_class::registered_override_handle(
                declared,
                self.sources.externals,
                self.sources.declarations,
            ) {
                Ok(handle) => handle.target(),
                Err(KlibBodyDeclineReason::UnsupportedDeclaration(_)) => continue,
                Err(reason) => return Err(reason),
            };
            // A member of a class private to its library has no provider handle of its own; the
            // edge then names the interface declaration it implements, as an installed class's
            // own override does.
            let implementation = self
                .sources
                .callees
                .reference_target(body)
                .unwrap_or(target);
            let overridden = crate::fir::ResolvedFunctionOverrideTarget::External(target);
            let signature = MemberSignature::selected(overridden_declaration, self.sources.bodies)?;
            let (applied_parameters, applied_result) = self.applied_override_signature(
                ir.declared_class_self_type(owner),
                overridden_declaration,
                &signature,
            )?;
            let records = ir.function_overrides.entry(owner).or_default();
            if records.iter().any(|edge| edge.overridden == overridden) {
                continue;
            }
            if overridden_declaration
                .declaration_modifiers()
                .is_some_and(|flags| flags.is_suspend())
                != suspend
            {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an inherited implementation's suspend modifier differs from its member declaration"
                        .to_owned(),
                ));
            }
            records.push(crate::ir::IrFunctionOverride {
                implementation: crate::fir::ResolvedFunctionOverrideTarget::External(
                    implementation,
                ),
                implementation_function: method,
                implementation_forwarder: None,
                implementation_owner: owner,
                overridden,
                overridden_owner: interface,
                overridden_semantic_role: overridden_declaration.semantic_role(),
                collection_barrier: None,
                overridden_is_interface: true,
                name: name.clone(),
                declared_parameters: signature.params,
                declared_result: signature.ret,
                applied_parameters,
                applied_result,
                implementation_parameters: params.clone(),
                implementation_parameter_identities: parameter_identities.clone(),
                overridden_parameter_identities: signature.identities,
                implementation_result: result,
                suspend,
                has_kotlin_superclass_override: false,
                depth: 0,
            });
        }
        Ok(())
    }

    fn applied_override_signature(
        &self,
        receiver: Option<Ty>,
        declaration: KlibBodyCallable<'_>,
        signature: &MemberSignature,
    ) -> Result<(Vec<Ty>, Ty), KlibBodyDeclineReason> {
        let Some(class) = declaration.class_contract().filter(|class| {
            declaration.compiled_parameters().is_some() && !class.parameters.formals.is_empty()
        }) else {
            return Ok((signature.params.clone(), signature.ret));
        };
        let applied = receiver
            .and_then(|receiver| self.applied_supertype(receiver, class.classifier))
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "the compiled override has no applied declaring supertype".to_owned(),
                )
            })?;
        super::super::same_library_class::substitute_applied_signature(
            &signature.params,
            signature.ret,
            &class.parameters.formals,
            applied.type_args(),
        )
    }

    /// Declare `function`, a member dispatch on an instance of the materialized class `member`
    /// reaches, as a method of the class, with the override edges a backend dispatches through.
    /// The class always carries it: a call site may select it only through what it overrides.
    fn declare_dispatched(
        &mut self,
        ir: &mut IrFile,
        member: super::MemberClass<'s>,
        arena: &'s KlibIrArena,
        function: &'s KlibIrFunction,
    ) -> Result<(), KlibBodyDeclineReason> {
        let module = &member.contract.module;
        let member_signature = |symbol: &crate::metadata::klib_ir::KlibIrSymbol| {
            crate::klib_libraries::member_signature(&symbol.signature).ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "an override names a declaration that is not a member".to_owned(),
                )
            })
        };
        let exact = |symbol: &crate::metadata::klib_ir::KlibIrSymbol| match self
            .sources
            .bodies
            .linked_origin(module, &member_signature(symbol)?)
        {
            KlibCalleeOrigin::Exact(identity) => Ok(identity),
            KlibCalleeOrigin::Missing | KlibCalleeOrigin::Ambiguous => {
                Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an override names a declaration without one exact producer".to_owned(),
                ))
            }
        };
        let provided = |identity: &KlibDependencyCallable| {
            let selected = match self.sources.callees.get(identity) {
                Some(KlibCalleeFact::Selected(callables)) => callables[0],
                _ => {
                    return Err(KlibBodyDeclineReason::SignatureMismatch(
                        "an override edge has no unique provider declaration".to_owned(),
                    ))
                }
            };
            let target = self.sources.callees.reference_target(identity).ok_or(
                KlibBodyDeclineReason::SignatureMismatch(
                    "an override edge has no frozen declaration".to_owned(),
                ),
            )?;
            Ok((selected, target))
        };
        let identity = exact(&function.base.symbol)?;
        let (selected, implementation) = provided(&identity)?;
        let mut edges = Vec::with_capacity(function.overridden.len());
        let overridden = function
            .overridden
            .iter()
            .map(|symbol| {
                self.sources
                    .bodies
                    .overridden_closure(module, &member_signature(symbol)?)
                    .map_err(|reason| KlibBodyDeclineReason::SignatureMismatch(reason.to_owned()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        for overridden in overridden.iter().flatten() {
            let (declaration, target) = provided(overridden)?;
            let Some(crate::types::SemanticCallableOwner::Classifier(owner)) =
                declaration.declaration_owner()
            else {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an overridden declaration is not a class member".to_owned(),
                ));
            };
            let interface = declaration
                .class_contract()
                .is_some_and(|class| class.kind == crate::libraries::TypeKind::Interface);
            edges.push((declaration, target, owner, interface));
        }
        let header = body_header(Some(selected), arena, function, self.sources.bodies)?;
        if header.value_receiver().is_none() {
            return Err(KlibBodyDeclineReason::SignatureMismatch(
                "a materialized class's dispatched member has no receiver".to_owned(),
            ));
        }
        let class = member.class;
        let receiver = member.contract.self_type();
        let realized_earlier = self.realized_classes.contains(&member.contract.classifier);
        let declared = if function.body.is_some() {
            self.queue(
                ir,
                &identity,
                Some(selected),
                arena,
                function,
                super::BodyHeader {
                    header,
                    value_member: Some(member),
                },
            )?
        } else {
            // An abstract member is a slot without an implementation. Its parameter defaults
            // still lower, for the entry a call leaving them out goes through.
            let declared = declare_function(ir, &header);
            if !function.type_parameters.is_empty() {
                super::super::function_lowering::sign_type_parameters(
                    ir,
                    declared,
                    function,
                    &header,
                    Some(selected),
                    &mut |name| {
                        self.bound_is_interface(&identity.module, header.type_parameters(), name)
                    },
                )?;
            }
            self.functions.insert(identity.clone(), declared);
            if let Some(receiver) = header.value_receiver() {
                self.member_receivers.insert(identity.clone(), receiver);
            }
            if header.defaults().iter().any(Option::is_some) {
                self.pending.push_back(super::PendingBody {
                    identity: identity.clone(),
                    arena,
                    symbol: &function.base.symbol,
                    statements: &[],
                    header,
                    function: declared,
                    initialization: None,
                    value_member: Some(member),
                    local_body: None,
                    static_initialization: None,
                    constructor_instance: None,
                    abstract_slot: true,
                });
            }
            declared
        };
        ir.dependency_methods.insert(implementation, declared);
        ir.classes[class as usize].methods.push(declared);
        ir.note_class_method(class, declared);
        let implementation_owner = ir.classes[class as usize].fq_name;
        let (params, result) = (
            ir.functions[declared as usize].params.clone(),
            ir.functions[declared as usize].ret,
        );
        let suspend = ir.suspend_funs.contains(&declared);
        let implementation_signature = MemberSignature::selected(selected, self.sources.bodies)?;
        for (declaration, target, owner, interface) in edges {
            if declaration
                .declaration_modifiers()
                .is_some_and(|flags| flags.is_suspend())
                != suspend
            {
                return Err(KlibBodyDeclineReason::SignatureMismatch(
                    "an override's suspend modifier differs from its member declaration".to_owned(),
                ));
            }
            let declaration_signature =
                MemberSignature::selected(declaration, self.sources.bodies)?;
            let (applied_parameters, applied_result) = self.applied_override_signature(
                Some(receiver),
                declaration,
                &declaration_signature,
            )?;
            ir.function_overrides
                .entry(implementation_owner)
                .or_default()
                .push(crate::ir::IrFunctionOverride {
                    implementation: crate::fir::ResolvedFunctionOverrideTarget::External(
                        implementation,
                    ),
                    implementation_function: Some(declared),
                    implementation_forwarder: None,
                    implementation_owner,
                    overridden: crate::fir::ResolvedFunctionOverrideTarget::External(target),
                    overridden_owner: owner,
                    overridden_semantic_role: declaration.semantic_role(),
                    collection_barrier: None,
                    overridden_is_interface: interface,
                    name: function.name.clone(),
                    declared_parameters: declaration_signature.params,
                    declared_result: declaration_signature.ret,
                    applied_parameters,
                    applied_result,
                    implementation_parameters: params.clone(),
                    implementation_parameter_identities: implementation_signature
                        .identities
                        .clone(),
                    overridden_parameter_identities: declaration_signature.identities,
                    implementation_result: result,
                    suspend,
                    has_kotlin_superclass_override: false,
                    depth: 0,
                });
        }
        let suspend = ir.suspend_funs.contains(&declared);
        super::super::function_type_invoke::publish_overrides(
            self.sources.declarations,
            self.sources.bodies,
            &identity.module,
            ir,
            &function.overridden,
            InvokeImplementation {
                implementation: Some(crate::fir::ResolvedFunctionOverrideTarget::External(
                    implementation,
                )),
                function: Some(declared),
                owner: implementation_owner,
                name: &function.name,
                parameters: &params,
                parameter_identities: selected.parameter_identities(),
                result,
                suspend,
            },
        )?;
        if realized_earlier {
            // An earlier unit published this member; this unit's copy only completes the class's
            // table and is called through that export.
            self.functions.remove(&identity);
            self.member_receivers.remove(&identity);
        }
        Ok(())
    }
}

/// The members of the value class `header` with bodies that override another declaration: the
/// ones dispatch reaches on a boxed instance of the class.
fn value_class_overrides<'s>(
    header: &super::super::class_headers::ClassMemberHeader<'s, 's>,
) -> Vec<&'s KlibIrFunction> {
    let arena = header.arena;
    header
        .class
        .members
        .iter()
        .flat_map(|member| match member {
            crate::metadata::klib_ir::tree::KlibIrMember::Function(function) => vec![*function],
            crate::metadata::klib_ir::tree::KlibIrMember::Property(property) => {
                [property.getter, property.setter]
                    .into_iter()
                    .flatten()
                    .collect()
            }
            _ => Vec::new(),
        })
        .map(|function| arena.function(function))
        .filter(|function| {
            !function.constructor && function.body.is_some() && !function.overridden.is_empty()
        })
        .collect()
}

/// The constructor a secondary constructor of a class without a primary one delegates to: its
/// superclass's selected constructor, `Any`'s when it names none.
fn secondary_delegation(
    plan: &super::super::class_initialization::ClassInitialization<'_, '_>,
    superclass: Option<crate::ir::ClassId>,
    constructors: &crate::fx_hash::HashMap<KlibDependencyCallable, super::MaterializedConstructor>,
) -> Result<crate::ir::CtorDelegateTarget, KlibBodyDeclineReason> {
    let Some(call) = &plan.superclass else {
        return Ok(crate::ir::CtorDelegateTarget::Super {
            owner: crate::types::wk::any(),
            target_params: Vec::new(),
            target: crate::ir::IrConstructorTarget::UNRESTRICTED_PRIMARY,
            default_masks: Vec::new(),
        });
    };
    // A materialized superclass names the constructor this unit already placed. A superclass the
    // target lays out itself keeps the primary ordinal and its external constructor identity.
    let ordinal = if superclass.is_some() {
        constructors
            .get(&call.constructor)
            .map(recorded_constructor_ordinal)
            .ok_or_else(|| {
                KlibBodyDeclineReason::SignatureMismatch(
                    "a superclass constructor was not materialized with the delegation".to_owned(),
                )
            })?
    } else {
        0
    };
    Ok(crate::ir::CtorDelegateTarget::Super {
        owner: call.owner,
        target_params: call.params.clone(),
        target: crate::ir::IrConstructorTarget {
            ordinal,
            access: crate::ir::IrConstructorAccess::Unrestricted,
        },
        default_masks: Vec::new(),
    })
}

/// Declare the private method that runs the constructor's statements after its delegation.
pub(super) fn secondary_initializer(
    ir: &mut IrFile,
    class: crate::ir::ClassId,
    self_type: Ty,
    header: &super::super::function_lowering::FunctionHeader,
) -> (crate::ir::FunId, crate::ir::ExprId) {
    let classifier = ir.classes[class as usize].fq_name_id();
    let function = declare_function(ir, header);
    ir.functions[function as usize].is_static = false;
    ir.functions[function as usize].dispatch_receiver = Some(classifier);
    ir.set_method_visibility(function, crate::types::Visibility::Private);
    let method =
        u32::try_from(ir.classes[class as usize].methods.len()).expect("a method index fits u32");
    ir.classes[class as usize].methods.push(function);
    ir.note_class_method(class, function);
    let receiver = ir.add_expr(IrExpr::GetValue(0));
    ir.set_logical_type(receiver, self_type);
    let args = header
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
    let run = ir.add_expr(IrExpr::MethodCall {
        class,
        index: method,
        receiver,
        args,
        type_arguments: Box::default(),
    });
    ir.set_logical_type(run, Ty::Unit);
    (function, run)
}

/// The class's secondary constructor delegates to `delegate` before running `initialize`.
/// The producer owns its Kotlin metadata.
pub(super) fn materialized_secondary(
    function: &crate::metadata::klib_ir::tree::KlibIrFunction,
    inner: bool,
    header: &super::super::function_lowering::FunctionHeader,
    delegate: crate::ir::CtorDelegateTarget,
    initialize: crate::ir::ExprId,
) -> crate::ir::IrSecondaryCtor {
    // An inner class's outer instance is the compiler-supplied prefix every constructor shares.
    let (prefix, params) = header.params().split_at(usize::from(inner));
    let params = params.to_vec();
    crate::ir::IrSecondaryCtor {
        annotations: crate::ir::DeclarationAnnotations::default(),
        parameter_annotations: Vec::new(),
        source_order: u32::MAX,
        lines: crate::ir::IrSecondaryCtorLines::default(),
        prefix_params: prefix.to_vec(),
        declared_spellings: Default::default(),
        named_params: function
            .regular_parameters
            .iter()
            .zip(&params)
            .map(|(parameter, ty)| (parameter.name.clone(), *ty))
            .collect(),
        metadata_visibility: None,
        return_value_status: Default::default(),
        generated_debug: crate::ir::IrGeneratedDeclarationDebug::None,
        vararg_index: None,
        defaults: vec![None; params.len()],
        delegate_prelude: Vec::new(),
        delegate_args: Vec::new(),
        default_parameters: Vec::new(),
        body: Some(initialize),
        delegate,
        synthetic: false,
        platform_visible: false,
        vc_params: false,
        param_checks: vec![None; params.len()],
        params,
    }
}

/// The place `constructor` took when its class was materialized: 0 for the primary, `n` for the
/// `n`th secondary. A class with no primary constructor still numbers its secondaries from 1.
fn recorded_constructor_ordinal(constructor: &super::MaterializedConstructor) -> u32 {
    constructor.secondary.map_or(0, |index| {
        u32::try_from(index + 1).expect("a constructor ordinal fits u32")
    })
}

fn set_materialized_modality(
    class: &mut IrClass,
    modality: crate::metadata::semantic::KotlinModality,
) {
    class.is_open = modality != crate::metadata::semantic::KotlinModality::Final;
    class.is_abstract = modality.is_abstract();
    class.is_sealed = modality == crate::metadata::semantic::KotlinModality::Sealed;
}

#[cfg(test)]
mod modality_tests {
    use super::*;

    #[test]
    fn sealed_materialization_retains_initializer_inventory_without_allocation() {
        let identity = KlibDependencyCallable {
            module: "producer".into(),
            declaration: KlibDeclarationSignature::Public(KlibPublicIdSignature::classifier(
                crate::types::type_name("sample/Sealed"),
            )),
        };
        let mut unit = DependencyBodyUnit::default();
        let mut class = IrClass::synthetic(crate::types::type_name("sample/Sealed"));
        set_materialized_modality(
            &mut class,
            crate::metadata::semantic::KotlinModality::Sealed,
        );
        assert!(class.is_sealed);
        unit.ir.classes.push(class);
        unit.classes.insert(identity.clone(), 0);
        unit.constructors.insert(
            identity.clone(),
            MaterializedConstructor {
                initializer: 0,
                secondary: None,
            },
        );
        assert_eq!(
            unit.initializing_constructors()
                .map(|(identity, _)| identity)
                .collect::<Vec<_>>(),
            vec![&identity]
        );
        assert!(unit.allocating_constructors().next().is_none());
        unit.ir.classes[0].is_abstract = false;
        assert!(unit.allocating_constructors().next().is_none());
        set_materialized_modality(
            &mut unit.ir.classes[0],
            crate::metadata::semantic::KotlinModality::Open,
        );
        assert_eq!(unit.allocating_constructors().count(), 1);
    }
}
