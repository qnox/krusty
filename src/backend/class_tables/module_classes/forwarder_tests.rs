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

/// The bridge at the slot of `Base`'s member `base`, wearing its signature and forwarding to the
/// forwarder numbered `ordinal` of `Derived`, which has a slot of its own.
fn assert_bridged(
    plan: &ModuleSlotPlan,
    base: PlanKey,
    ordinal: u32,
    (parameters, result): (Vec<Ty>, Ty),
) {
    let inherited = plan.table(TypeName::from("Base")).unwrap().unwrap().slots[&base];
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    let key = PlanKey::Forwarder {
        class: TypeName::from("Derived"),
        ordinal,
    };
    let own = derived.slots[&key];
    assert_ne!(own, inherited);
    assert_eq!(derived.entries[own as usize], PlannedSlot::Member(key));
    assert_eq!(
        derived.entries[inherited as usize],
        PlannedSlot::DeclaredBridge {
            parameters: parameters.into_boxed_slice(),
            result,
            target_slot: own,
            target: key,
        }
    );
}

#[test]
fn a_dependency_function_forwarder_with_other_carriers_leaves_a_bridge() {
    let target = ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(42));
    let any = Ty::obj("kotlin/Any");
    for (parameters, result) in [(vec![Ty::Int], Ty::String), (vec![Ty::String], Ty::Int)] {
        let plan = function_plan(parameters, result);
        assert_bridged(&plan, PlanKey::function(target), 0, (vec![any], any));
    }
}

#[test]
fn a_forwarder_takes_the_first_of_two_inherited_class_slots_and_bridges_the_other() {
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
            source: None,
            parameters: Box::default(),
            result: Ty::String,
            suspend: false,
            realizes: targets.into_iter().map(ForwardedMember::Function).collect(),
            any_member: None,
        }],
    );
    let base = plan.table(TypeName::from("Base")).unwrap().unwrap();
    let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
    let [first, second] = targets.map(|target| base.slots[&PlanKey::function(target)]);
    let key = PlanKey::Forwarder {
        class: TypeName::from("Derived"),
        ordinal: 0,
    };
    assert_eq!(derived.slots[&key], first);
    assert_eq!(derived.entries[first as usize], PlannedSlot::Member(key));
    assert_eq!(
        derived.entries[second as usize],
        PlannedSlot::DeclaredBridge {
            parameters: Box::default(),
            result: Ty::String,
            target_slot: first,
            target: key,
        }
    );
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
fn dependency_property_forwarders_with_other_carriers_leave_a_bridge() {
    let target = ResolvedPropertyOverrideTarget::External(ExternalCallableId::from_raw(57));
    let any = Ty::obj("kotlin/Any");
    for (receiver, getter, setter, bridged) in [
        (Ty::Int, Ty::String, Ty::String, [true, true]),
        (Ty::String, Ty::Int, Ty::String, [true, false]),
        (Ty::String, Ty::String, Ty::Int, [false, true]),
    ] {
        let plan = property_plan(receiver, getter, setter);
        if bridged[0] {
            let declared = (vec![Ty::String], any);
            assert_bridged(&plan, PlanKey::accessor(target, false), 0, declared);
        }
        if bridged[1] {
            let declared = (vec![Ty::String, any], Ty::Unit);
            assert_bridged(&plan, PlanKey::accessor(target, true), 1, declared);
        }
        let base = plan.table(TypeName::from("Base")).unwrap().unwrap();
        let derived = plan.table(TypeName::from("Derived")).unwrap().unwrap();
        let added = bridged.into_iter().filter(|&bridged| bridged).count() as u32;
        assert_eq!(derived.len(), base.len() + added);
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
                source: Some(DelegatedForwarderKey::Function(function_id)),
                ..forwarder(
                    vec![],
                    Ty::String,
                    ForwardedMember::Function(function_target),
                )
            },
            ModuleForwarder {
                source: Some(DelegatedForwarderKey::PropertyGetter(property_id)),
                ..forwarder(vec![], Ty::String, ForwardedMember::Getter(property_target))
            },
            ModuleForwarder {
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
