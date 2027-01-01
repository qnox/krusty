use super::super::module_slots::{ModuleSlotPlan, PlanKey, PlannedSlot};
use super::super::Representation;
use super::*;
use crate::fir::ExternalCallableId;

struct IntsAndReferences;

impl Representation for IntsAndReferences {
    fn same(&self, left: Ty, right: Ty) -> bool {
        left == right
            || (left != Ty::Int && left != Ty::Unit && right != Ty::Int && right != Ty::Unit)
    }

    fn owns_base(&self, _: TypeName) -> bool {
        false
    }
}

fn plan(members: Vec<ModuleMember>, forwarders: Vec<ModuleForwarder>) -> ModuleSlotPlan {
    let mut classes = HashMap::default();
    for (name, dependency, superclass, members, forwarders) in [
        ("Base", true, None, members, Vec::new()),
        (
            "Derived",
            false,
            Some(TypeName::from("Base")),
            Vec::new(),
            forwarders,
        ),
    ] {
        classes.insert(
            TypeName::from(name),
            ModuleClass {
                dependency,
                superclass,
                function_type_arities: Box::default(),
                members: members.into_boxed_slice(),
                function_overrides: Box::default(),
                property_overrides: Box::default(),
                forwarders: forwarders.into_boxed_slice(),
            },
        );
    }
    ModuleSlotPlan::build(
        &ModuleClasses {
            classes,
            ..ModuleClasses::default()
        },
        &IntsAndReferences,
    )
}

fn forwarder(parameters: Vec<Ty>, result: Ty, realizes: ForwardedMember) -> ModuleForwarder {
    ModuleForwarder {
        invoke: false,
        source: None,
        parameters: parameters.into_boxed_slice(),
        result,
        suspend: false,
        realizes: vec![realizes].into_boxed_slice(),
        any_member: None,
    }
}

fn function_plan(parameters: Vec<Ty>, result: Ty) -> ModuleSlotPlan {
    let target = ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(42));
    plan(
        vec![ModuleMember::Function {
            callable: target,
            parameters: vec![Ty::obj("kotlin/Any")].into_boxed_slice(),
            result: Ty::obj("kotlin/Any"),
            suspend: false,
        }],
        vec![forwarder(
            parameters,
            result,
            ForwardedMember::Function(target),
        )],
    )
}

#[test]
fn a_forwarder_reuses_the_exact_dependency_function_slot() {
    let plan = function_plan(vec![Ty::String], Ty::String);
    let target = ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(42));
    let base = plan.table(TypeName::from("Base")).unwrap().unwrap();
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    let inherited = base.slots[&PlanKey::function(target)];
    let key = PlanKey::Forwarder {
        class: TypeName::from("Derived"),
        ordinal: 0,
    };
    assert_eq!(derived.slots[&key], inherited);
    assert_eq!(
        derived.entries[inherited as usize],
        PlannedSlot::Member(key)
    );
    assert_eq!(derived.len(), base.len(), "the forwarder appends no slot");
}

#[test]
fn a_suspend_forwarder_is_compared_by_its_continuation_carried_signature() {
    let target = ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(42));
    let plan = plan(
        vec![ModuleMember::Function {
            callable: target,
            parameters: vec![Ty::obj("kotlin/Any")].into_boxed_slice(),
            result: Ty::obj("kotlin/Any"),
            suspend: true,
        }],
        vec![ModuleForwarder {
            invoke: false,
            suspend: true,
            ..forwarder(
                vec![Ty::String],
                Ty::String,
                ForwardedMember::Function(target),
            )
        }],
    );
    let base = plan.table(TypeName::from("Base")).unwrap().unwrap();
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    let key = PlanKey::Forwarder {
        class: TypeName::from("Derived"),
        ordinal: 0,
    };
    assert_eq!(derived.slots[&key], base.slots[&PlanKey::function(target)]);
}

#[test]
fn a_dependency_function_forwarder_cannot_change_parameter_or_result_carriers() {
    for (parameters, result) in [(vec![Ty::Int], Ty::String), (vec![Ty::String], Ty::Int)] {
        let plan = function_plan(parameters, result);
        assert!(plan
            .table(TypeName::from("Derived"))
            .unwrap()
            .unwrap_err()
            .contains("carried differently"));
    }
}

#[test]
fn a_forwarder_cannot_choose_between_distinct_inherited_class_slots() {
    let targets = [42, 43]
        .map(|raw| ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(raw)));
    let plan = plan(
        targets
            .iter()
            .map(|&callable| ModuleMember::Function {
                callable,
                parameters: Box::default(),
                result: Ty::String,
                suspend: false,
            })
            .collect(),
        vec![ModuleForwarder {
            invoke: false,
            source: None,
            parameters: Box::default(),
            result: Ty::String,
            suspend: false,
            realizes: targets.into_iter().map(ForwardedMember::Function).collect(),
            any_member: None,
        }],
    );
    assert!(plan
        .table(TypeName::from("Derived"))
        .unwrap()
        .unwrap_err()
        .contains("different slots"));
}

fn property_plan(receiver: Ty, getter: Ty, setter: Ty) -> ModuleSlotPlan {
    let target = ResolvedPropertyOverrideTarget::External(ExternalCallableId::from_raw(57));
    plan(
        vec![ModuleMember::Property {
            property: target,
            accessor_parameters: vec![Ty::String].into_boxed_slice(),
            value: Ty::obj("kotlin/Any"),
            getter_value: Ty::obj("kotlin/Any"),
            getter: true,
            setter: true,
        }],
        vec![
            forwarder(vec![receiver], getter, ForwardedMember::Getter(target)),
            forwarder(
                vec![receiver, setter],
                Ty::Unit,
                ForwardedMember::Setter(target),
            ),
        ],
    )
}

#[test]
fn property_forwarders_reuse_both_dependency_accessor_slots() {
    let plan = property_plan(Ty::String, Ty::String, Ty::String);
    let target = ResolvedPropertyOverrideTarget::External(ExternalCallableId::from_raw(57));
    let base = plan.table(TypeName::from("Base")).unwrap().unwrap();
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    for (ordinal, setter) in [(0, false), (1, true)] {
        let inherited = base.slots[&PlanKey::accessor(target, setter)];
        let key = PlanKey::Forwarder {
            class: TypeName::from("Derived"),
            ordinal,
        };
        assert_eq!(derived.slots[&key], inherited);
        assert_eq!(
            derived.entries[inherited as usize],
            PlannedSlot::Member(key)
        );
    }
    assert_eq!(derived.len(), base.len(), "neither accessor appends a slot");
}

#[test]
fn dependency_property_forwarders_check_receiver_getter_and_setter_carriers() {
    for (receiver, getter, setter) in [
        (Ty::Int, Ty::String, Ty::String),
        (Ty::String, Ty::Int, Ty::String),
        (Ty::String, Ty::String, Ty::Int),
    ] {
        let plan = property_plan(receiver, getter, setter);
        assert!(plan
            .table(TypeName::from("Derived"))
            .unwrap()
            .unwrap_err()
            .contains("carried differently"));
    }
}

#[test]
fn a_forwarder_of_a_redeclared_any_member_answers_at_its_fixed_slot() {
    // `interface I { override fun equals(other: Any?): Boolean }` and `class Derived : I by d`:
    // the interface member keeps `kotlin.Any.equals`'s role, so the forwarder replaces that slot
    // rather than appending one that `==` never dispatches through.
    let interface_equals =
        ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(7));
    let plan = plan(
        Vec::new(),
        vec![ModuleForwarder {
            invoke: false,
            source: None,
            parameters: vec![Ty::nullable(Ty::obj("kotlin/Any"))].into_boxed_slice(),
            result: Ty::Boolean,
            suspend: false,
            realizes: vec![ForwardedMember::Function(interface_equals)].into_boxed_slice(),
            any_member: Some(crate::types::any_member::AnyMember::Equals),
        }],
    );
    let base = plan.table(TypeName::from("Base")).unwrap().unwrap();
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    let key = PlanKey::Forwarder {
        class: TypeName::from("Derived"),
        ordinal: 0,
    };
    let equals = super::super::AnyMember::Equals.slot();
    assert_eq!(derived.slots[&key], equals);
    assert_eq!(derived.entries[equals as usize], PlannedSlot::Member(key));
    assert_eq!(derived.len(), base.len(), "the forwarder appends no slot");
}

#[test]
fn delegated_forwarder_keys_resolve_to_their_planned_forwarder_slots() {
    let function_target = ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(7));
    let property_target = ResolvedPropertyOverrideTarget::External(ExternalCallableId::from_raw(9));
    let function_id = ResolvedDelegatedMemberId {
        classifier: DeclarationId::from_raw(3),
        delegation: 0,
        member: 0,
    };
    let property_id = ResolvedDelegatedMemberId {
        classifier: DeclarationId::from_raw(3),
        delegation: 0,
        member: 1,
    };
    let plan = plan(
        Vec::new(),
        vec![
            ModuleForwarder {
                invoke: false,
                source: Some(DelegatedForwarderKey::Function(function_id)),
                ..forwarder(
                    vec![],
                    Ty::String,
                    ForwardedMember::Function(function_target),
                )
            },
            ModuleForwarder {
                invoke: false,
                source: Some(DelegatedForwarderKey::PropertyGetter(property_id)),
                ..forwarder(vec![], Ty::String, ForwardedMember::Getter(property_target))
            },
            ModuleForwarder {
                invoke: false,
                source: Some(DelegatedForwarderKey::PropertySetter(property_id)),
                ..forwarder(
                    vec![Ty::String],
                    Ty::Unit,
                    ForwardedMember::Setter(property_target),
                )
            },
        ],
    );
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    for (ordinal, source) in [
        (0, DelegatedForwarderKey::Function(function_id)),
        (1, DelegatedForwarderKey::PropertyGetter(property_id)),
        (2, DelegatedForwarderKey::PropertySetter(property_id)),
    ] {
        let key = plan.delegated_forwarder_key(source);
        let expected = PlanKey::Forwarder {
            class: TypeName::from("Derived"),
            ordinal,
        };
        assert_eq!(key, Some(expected));
        assert!(derived.slots.contains_key(&expected));
    }
}

#[test]
fn subclass_override_of_delegated_interface_function_replaces_forwarder_slot() {
    let iface_fn = ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(1));
    let sub_fn = ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(2));
    let mut classes = HashMap::default();
    classes.insert(
        TypeName::from("Delegating"),
        ModuleClass {
            dependency: false,
            superclass: None,
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::from([ModuleForwarder {
                source: None,
                parameters: Box::from([Ty::Int]),
                result: Ty::String,
                suspend: true,
                realizes: Box::from([ForwardedMember::Function(iface_fn)]),
                any_member: None,
            }]),
        },
    );
    classes.insert(
        TypeName::from("Inheriting"),
        ModuleClass {
            dependency: false,
            superclass: Some(TypeName::from("Delegating")),
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::default(),
        },
    );
    classes.insert(
        TypeName::from("Overriding"),
        ModuleClass {
            dependency: false,
            superclass: Some(TypeName::from("Inheriting")),
            function_type_arities: Box::default(),
            members: Box::from([ModuleMember::Function {
                callable: sub_fn,
                parameters: Box::from([Ty::Int]),
                result: Ty::String,
                suspend: true,
            }]),
            function_overrides: Box::from([ModuleFunctionOverride {
                implementation: sub_fn,
                overridden_owner: TypeName::from("Iface"),
                overridden: iface_fn,
                overridden_is_interface: true,
                overridden_role: None,
                any_member: None,
            }]),
            property_overrides: Box::default(),
            forwarders: Box::default(),
        },
    );
    let plan = ModuleSlotPlan::build(
        &ModuleClasses {
            classes,
            ..ModuleClasses::default()
        },
        &IntsAndReferences,
    );
    let delegating = plan.table(TypeName::from("Delegating")).unwrap().unwrap();
    let overriding = plan.table(TypeName::from("Overriding")).unwrap().unwrap();
    let forwarder_slot = delegating.slots[&PlanKey::Forwarder {
        class: TypeName::from("Delegating"),
        ordinal: 0,
    }];
    assert_eq!(overriding.slots[&PlanKey::function(sub_fn)], forwarder_slot);
    assert_eq!(
        overriding.entries[forwarder_slot as usize],
        PlannedSlot::Member(PlanKey::function(sub_fn))
    );
    assert_eq!(overriding.len(), delegating.len());
}

#[test]
fn subclass_override_of_delegated_function_bridges_different_carriers() {
    let iface_fn = ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(1));
    let sub_fn = ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(2));
    let mut classes = HashMap::default();
    classes.insert(
        TypeName::from("Delegating"),
        ModuleClass {
            dependency: false,
            superclass: None,
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::from([ModuleForwarder {
                source: None,
                parameters: Box::default(),
                result: Ty::obj("kotlin/Any"),
                suspend: false,
                realizes: Box::from([ForwardedMember::Function(iface_fn)]),
                any_member: None,
            }]),
        },
    );
    classes.insert(
        TypeName::from("Overriding"),
        ModuleClass {
            dependency: false,
            superclass: Some(TypeName::from("Delegating")),
            function_type_arities: Box::default(),
            members: Box::from([ModuleMember::Function {
                callable: sub_fn,
                parameters: Box::default(),
                result: Ty::Int,
                suspend: false,
            }]),
            function_overrides: Box::from([ModuleFunctionOverride {
                implementation: sub_fn,
                overridden_owner: TypeName::from("Iface"),
                overridden: iface_fn,
                overridden_is_interface: true,
                overridden_role: None,
                any_member: None,
            }]),
            property_overrides: Box::default(),
            forwarders: Box::default(),
        },
    );
    let plan = ModuleSlotPlan::build(
        &ModuleClasses {
            classes,
            ..ModuleClasses::default()
        },
        &IntsAndReferences,
    );
    let delegating = plan.table(TypeName::from("Delegating")).unwrap().unwrap();
    let overriding = plan.table(TypeName::from("Overriding")).unwrap().unwrap();
    let forwarder_slot = delegating.slots[&PlanKey::Forwarder {
        class: TypeName::from("Delegating"),
        ordinal: 0,
    }];
    let own_slot = overriding.slots[&PlanKey::function(sub_fn)];
    assert_ne!(own_slot, forwarder_slot);
    assert!(matches!(
        overriding.entries[forwarder_slot as usize],
        PlannedSlot::DeclaredBridge {
            target_slot,
            result,
            ..
        } if target_slot == own_slot && result == Ty::obj("kotlin/Any")
    ));
}

#[test]
fn subclass_override_of_delegated_property_replaces_forwarder_slots() {
    let iface_prop = ResolvedPropertyOverrideTarget::Module(PropertyId::from_raw(1));
    let sub_prop = ResolvedPropertyOverrideTarget::Module(PropertyId::from_raw(2));
    let mut classes = HashMap::default();
    classes.insert(
        TypeName::from("Delegating"),
        ModuleClass {
            dependency: false,
            superclass: None,
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::from([
                forwarder(vec![], Ty::String, ForwardedMember::Getter(iface_prop)),
                forwarder(
                    vec![Ty::String],
                    Ty::Unit,
                    ForwardedMember::Setter(iface_prop),
                ),
            ]),
        },
    );
    classes.insert(
        TypeName::from("Overriding"),
        ModuleClass {
            dependency: false,
            superclass: Some(TypeName::from("Delegating")),
            function_type_arities: Box::default(),
            members: Box::from([ModuleMember::Property {
                property: sub_prop,
                accessor_parameters: Box::default(),
                value: Ty::String,
                getter_value: Ty::String,
                getter: true,
                setter: true,
            }]),
            function_overrides: Box::default(),
            property_overrides: Box::from([ModulePropertyOverride {
                implementation: sub_prop,
                overridden: iface_prop,
                overridden_is_interface: true,
                declared_type: Ty::String,
                implementation_type: Ty::String,
                declared_receiver: None,
                implementation_receiver: None,
                declared_contexts: Vec::new(),
                implementation_contexts: Vec::new(),
                depth: 1,
            }]),
            forwarders: Box::default(),
        },
    );
    let plan = ModuleSlotPlan::build(
        &ModuleClasses {
            classes,
            ..ModuleClasses::default()
        },
        &IntsAndReferences,
    );
    let delegating = plan.table(TypeName::from("Delegating")).unwrap().unwrap();
    let overriding = plan.table(TypeName::from("Overriding")).unwrap().unwrap();
    let getter_slot = delegating.slots[&PlanKey::Forwarder {
        class: TypeName::from("Delegating"),
        ordinal: 0,
    }];
    let setter_slot = delegating.slots[&PlanKey::Forwarder {
        class: TypeName::from("Delegating"),
        ordinal: 1,
    }];
    assert_eq!(
        overriding.slots[&PlanKey::accessor(sub_prop, false)],
        getter_slot
    );
    assert_eq!(
        overriding.slots[&PlanKey::accessor(sub_prop, true)],
        setter_slot
    );
    assert_eq!(overriding.len(), delegating.len());
}

#[test]
fn subclass_redelegating_interface_replaces_parent_forwarder_slot() {
    let iface_fn = ResolvedFunctionOverrideTarget::Module(CallableId::from_raw(1));
    let mut classes = HashMap::default();
    classes.insert(
        TypeName::from("Delegating"),
        ModuleClass {
            dependency: false,
            superclass: None,
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::from([forwarder(
                vec![Ty::Int],
                Ty::String,
                ForwardedMember::Function(iface_fn),
            )]),
        },
    );
    classes.insert(
        TypeName::from("Redelegating"),
        ModuleClass {
            dependency: false,
            superclass: Some(TypeName::from("Delegating")),
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::from([forwarder(
                vec![Ty::Int],
                Ty::String,
                ForwardedMember::Function(iface_fn),
            )]),
        },
    );
    let plan = ModuleSlotPlan::build(
        &ModuleClasses {
            classes,
            ..ModuleClasses::default()
        },
        &IntsAndReferences,
    );
    let delegating = plan.table(TypeName::from("Delegating")).unwrap().unwrap();
    let redelegating = plan.table(TypeName::from("Redelegating")).unwrap().unwrap();
    let parent_slot = delegating.slots[&PlanKey::Forwarder {
        class: TypeName::from("Delegating"),
        ordinal: 0,
    }];
    let child_key = PlanKey::Forwarder {
        class: TypeName::from("Redelegating"),
        ordinal: 0,
    };
    assert_eq!(redelegating.slots[&child_key], parent_slot);
    assert_eq!(
        redelegating.entries[parent_slot as usize],
        PlannedSlot::Member(child_key)
    );
    assert_eq!(redelegating.len(), delegating.len());
}
