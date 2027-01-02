use super::fixtures::{
    add_method, class, field, function, record_any_override, record_external_interface_override,
    record_override,
};
use super::*;
use crate::ir::IrFile;

/// A target carrying every `Int` as a machine integer and everything else as a reference, owning
/// no base of its own.
struct IntsAndReferences;

impl Representation for IntsAndReferences {
    fn same(&self, a: Ty, b: Ty) -> bool {
        (a != Ty::Int) == (b != Ty::Int)
    }

    fn owns_base(&self, _: TypeName) -> bool {
        false
    }
}

fn tables(ir: &IrFile) -> Result<NumberedClassTables, Unsupported> {
    build_numbered(
        &IntsAndReferences,
        ir,
        &super::module_slots::ModuleSlotPlan::empty(),
        None,
        &mut Default::default(),
        &|_| None,
    )
}

#[test]
fn a_root_table_is_kotlin_any_by_role() {
    let mut ir = IrFile::default();
    let point = class(&mut ir, "Point", "kotlin/Any", 0);
    let tables = tables(&ir).expect("tables");
    assert_eq!(
        tables.table(point).vtable,
        vec![
            Slot::AnyMember(AnyMember::Equals),
            Slot::AnyMember(AnyMember::HashCode),
            Slot::AnyMember(AnyMember::ToString),
        ]
    );
    assert_eq!(tables.table(point).superclass, None);
    assert_eq!(tables.table(point).first_field, 0);
}

#[test]
fn an_override_of_an_any_member_takes_its_fixed_slot_from_the_declared_signature_alone() {
    let mut ir = IrFile::default();
    let point = class(&mut ir, "Point", "kotlin/Any", 0);
    let to_string = add_method(
        &mut ir,
        point,
        function("toString", "Point", vec![], Ty::String, false),
    );
    let equals = add_method(
        &mut ir,
        point,
        function(
            "equals",
            "Point",
            vec![Ty::nullable(Ty::obj_name(crate::types::wk::any()))],
            Ty::Boolean,
            false,
        ),
    );
    let unrelated = add_method(
        &mut ir,
        point,
        function("hashCode", "Point", vec![], Ty::Long, false),
    );
    record_any_override(&mut ir, point, to_string, vec![], Ty::String);
    record_any_override(
        &mut ir,
        point,
        equals,
        vec![Ty::nullable(Ty::obj_name(crate::types::wk::any()))],
        Ty::Boolean,
    );
    // A declaration whose declared result is not `hashCode`'s `Int` is no `kotlin.Any` member.
    record_any_override(&mut ir, point, unrelated, vec![], Ty::Long);
    let tables = tables(&ir).expect("tables");
    assert_eq!(tables.slot(point, &SlotKey::Function(equals)), Some(0));
    assert_eq!(tables.slot(point, &SlotKey::Function(to_string)), Some(2));
    assert_ne!(tables.slot(point, &SlotKey::Function(unrelated)), Some(1));
}

#[test]
fn own_fields_follow_every_superclass_field() {
    let mut ir = IrFile::default();
    let a = class(&mut ir, "A", "kotlin/Any", 0);
    ir.classes[a as usize].fields = vec![field("x", Ty::Int), field("y", Ty::String)];
    let b = class(&mut ir, "B", "A", 1);
    ir.classes[b as usize].fields = vec![field("z", Ty::Long)];
    let c = class(&mut ir, "C", "B", 2);
    let tables = tables(&ir).expect("tables");
    assert_eq!(tables.table(b).superclass, Some(a));
    assert_eq!(tables.table(b).first_field, 2);
    assert_eq!(tables.table(c).first_field, 3);
    assert_eq!(tables.order, vec![a, b, c]);
}

#[test]
fn an_override_carried_differently_takes_its_own_slot_and_bridges_the_base_slot() {
    let mut ir = IrFile::default();
    let a = class(&mut ir, "A", "kotlin/Any", 0);
    let b = class(&mut ir, "B", "A", 1);
    let declared = add_method(
        &mut ir,
        a,
        function("get", "A", vec![], Ty::obj("kotlin/Any"), false),
    );
    let same = add_method(
        &mut ir,
        a,
        function("put", "A", vec![Ty::obj("kotlin/Any")], Ty::Unit, false),
    );
    let narrowed = add_method(&mut ir, b, function("get", "B", vec![], Ty::Int, false));
    let kept = add_method(
        &mut ir,
        b,
        function("put", "B", vec![Ty::String], Ty::Unit, false),
    );
    record_override(&mut ir, b, narrowed, declared);
    record_override(&mut ir, b, kept, same);
    let tables = tables(&ir).expect("tables");
    let table = tables.table(b);
    assert_eq!(
        table.vtable,
        vec![
            Slot::AnyMember(AnyMember::Equals),
            Slot::AnyMember(AnyMember::HashCode),
            Slot::AnyMember(AnyMember::ToString),
            Slot::Bridge {
                declared,
                target_slot: Some(5),
                target: narrowed,
            },
            Slot::Function(kept),
            Slot::Function(narrowed),
        ]
    );
    assert_eq!(tables.slot(b, &SlotKey::Function(narrowed)), Some(5));
    assert_eq!(tables.slot(b, &SlotKey::Function(kept)), Some(4));
}

#[test]
fn a_superclass_no_file_declares_is_declined_unless_the_target_owns_it() {
    struct OwnsEverything;
    impl Representation for OwnsEverything {
        fn same(&self, a: Ty, b: Ty) -> bool {
            a == b
        }
        fn owns_base(&self, _: TypeName) -> bool {
            true
        }
    }
    let mut ir = IrFile::default();
    let error = class(&mut ir, "Failure", "kotlin/Throwable", 0);
    assert_eq!(
        tables(&ir).map(|_| ()),
        Err(
            "a superclass declared outside this file (`Failure` extends `kotlin/Throwable`)"
                .to_string()
        )
    );
    let owned = build_numbered(
        &OwnsEverything,
        &ir,
        &super::module_slots::ModuleSlotPlan::empty(),
        None,
        &mut Default::default(),
        &|_| None,
    )
    .expect("tables");
    assert_eq!(owned.table(error).superclass, None);
}

/// A target whose runtime owns `kotlin.Throwable` and lays its tables out with `message` and
/// `cause` after `kotlin.Any`'s three.
struct OwnsThrowable;

impl Representation for OwnsThrowable {
    fn same(&self, a: Ty, b: Ty) -> bool {
        a == b
    }

    fn owns_base(&self, superclass: TypeName) -> bool {
        superclass == crate::types::type_name("kotlin/Throwable")
    }

    fn runtime_exception_base(&self, superclass: TypeName) -> bool {
        self.owns_base(superclass)
    }
}

#[test]
fn a_class_extending_a_runtime_exception_starts_from_its_throwable_table() {
    let mut ir = IrFile::default();
    let failure = class(&mut ir, "Failure", "kotlin/Throwable", 0);
    let child = class(&mut ir, "Child", "Failure", 1);
    let own = add_method(
        &mut ir,
        child,
        function("describe", "Child", vec![], Ty::String, false),
    );
    let numbered = build_numbered(
        &OwnsThrowable,
        &ir,
        &super::module_slots::ModuleSlotPlan::empty(),
        None,
        &mut Default::default(),
        &|_| None,
    )
    .expect("tables");
    let throwable_prefix = vec![
        Slot::AnyMember(AnyMember::Equals),
        Slot::AnyMember(AnyMember::HashCode),
        Slot::AnyMember(AnyMember::ToString),
        Slot::ThrowableMember(ThrowableMember::Message),
        Slot::ThrowableMember(ThrowableMember::Cause),
    ];
    assert_eq!(numbered.table(failure).vtable, throwable_prefix);
    let mut inherited = throwable_prefix;
    inherited.push(Slot::Function(own));
    assert_eq!(numbered.table(child).vtable, inherited);
    assert_eq!(numbered.slot(child, &SlotKey::Function(own)), Some(5));
    assert_eq!(ThrowableMember::Message.slot(), 3);
    assert_eq!(ThrowableMember::Cause.slot(), 4);
    assert_eq!(THROWABLE_SLOTS, 5);
}

#[test]
fn a_class_extending_any_has_no_throwable_slots() {
    let mut ir = IrFile::default();
    let plain = class(&mut ir, "Plain", "kotlin/Any", 0);
    let numbered = build_numbered(
        &OwnsThrowable,
        &ir,
        &super::module_slots::ModuleSlotPlan::empty(),
        None,
        &mut Default::default(),
        &|_| None,
    )
    .expect("tables");
    assert_eq!(numbered.table(plain).vtable.len(), ANY_SLOTS as usize);
}

/// An interface of `ir` with abstract members `names`, which no module numbering knows: what a
/// KLIB lowering unit installs.
fn installed_interface(ir: &mut IrFile, name: &str, names: &[&str]) -> (ClassId, Vec<FunId>) {
    let id = class(ir, name, "kotlin/Any", 0);
    ir.classes[id as usize].is_interface = true;
    let members = names
        .iter()
        .map(|member| add_method(ir, id, function(member, name, vec![Ty::Int], Ty::Int, true)))
        .collect();
    (id, members)
}

#[test]
fn an_installed_interface_numbers_its_members_in_declaration_order() {
    let mut ir = IrFile::default();
    let (first, first_members) = installed_interface(&mut ir, "Sink", &["put", "peek"]);
    let (second, second_members) = installed_interface(&mut ir, "Source", &["take"]);
    let numbered = tables(&ir).expect("an installed interface is numbered by the IR it lives in");
    let numbers = &numbered.numbers;
    let key = |function| super::module_slots::PlanKey::Installed(function);
    assert_eq!(
        [first_members[0], first_members[1], second_members[0]]
            .map(|function| numbers.number(key(function))),
        [Some(0), Some(1), Some(2)]
    );
    // The module's own count: installed numbers are the module's files' to share beyond it.
    assert_eq!(numbers.count(), 0);
    assert_eq!(
        numbers.numbers_of(&[ir.classes[second as usize].fq_name].into_iter().collect()),
        vec![2]
    );
    assert_eq!(
        numbers
            .function_carriers(key(first_members[0]))
            .map(|(parameters, result)| (parameters.to_vec(), result)),
        Some((vec![Ty::Int], Ty::Int))
    );
    let _ = first;
}

/// Two files of one module share the numbers beyond the module's own: an interface both install
/// keeps its numbers in each, an interface only one installs takes numbers no other member has,
/// and a number a target takes afterwards is fresh too.
#[test]
fn installed_interfaces_of_two_files_share_one_numbering() {
    let mut extended = super::module_interfaces::ExtendedNumbers::default();
    let mut numbered = |names: &[(&str, &[&str])]| {
        let mut ir = IrFile::default();
        let members = names
            .iter()
            .map(|(name, members)| installed_interface(&mut ir, name, members).1)
            .collect::<Vec<_>>();
        let tables = build_numbered(
            &IntsAndReferences,
            &ir,
            &super::module_slots::ModuleSlotPlan::empty(),
            None,
            &mut extended,
            &|_| None,
        )
        .expect("installed interfaces are numbered");
        members
            .iter()
            .map(|functions| {
                functions
                    .iter()
                    .map(|&function| {
                        tables
                            .numbers
                            .number(super::module_slots::PlanKey::Installed(function))
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let first = numbered(&[("Sink", &["put", "peek"])]);
    let second = numbered(&[("Source", &["take"]), ("Sink", &["put", "peek"])]);
    assert_eq!(first, vec![vec![Some(0), Some(1)]]);
    assert_eq!(second, vec![vec![Some(2)], vec![Some(0), Some(1)]]);
    assert_eq!(extended.fresh(0), 3);
}

#[test]
fn an_installed_interface_is_the_only_one_its_itable_implements() {
    let mut ir = IrFile::default();
    let (sink, _) = installed_interface(&mut ir, "Sink", &["put"]);
    let numbered = tables(&ir).expect("tables");
    assert_eq!(
        numbered.interface_tables.implemented[sink as usize],
        vec![ir.classes[sink as usize].fq_name]
    );
}

#[test]
fn an_installed_interface_declared_before_its_installed_base_is_refused() {
    let mut ir = IrFile::default();
    let (derived, _) = installed_interface(&mut ir, "Derived", &["take"]);
    let (_, _) = installed_interface(&mut ir, "Base", &["put"]);
    ir.classes[derived as usize]
        .interfaces
        .push_name(crate::types::type_name("Base"));
    assert_eq!(
        tables(&ir).map(|_| ()),
        Err(
            "an installed interface extending one with module-wide numbers (`Derived`)".to_string()
        )
    );
}

#[test]
fn an_installed_interface_extending_another_installed_one_is_refused() {
    let mut ir = IrFile::default();
    let (_, _) = installed_interface(&mut ir, "Base", &["put"]);
    let (derived, _) = installed_interface(&mut ir, "Derived", &["take"]);
    ir.classes[derived as usize]
        .interfaces
        .push_name(crate::types::type_name("Base"));
    assert_eq!(
        tables(&ir).map(|_| ()),
        Err(
            "an installed interface extending one with module-wide numbers (`Derived`)".to_string()
        )
    );
}

#[test]
fn an_installed_interface_extending_an_installed_one_without_members_is_numbered() {
    let mut ir = IrFile::default();
    let (_, _) = installed_interface(&mut ir, "Base", &[]);
    let (derived, members) = installed_interface(&mut ir, "Derived", &["take"]);
    ir.classes[derived as usize]
        .interfaces
        .push_name(crate::types::type_name("Base"));
    let numbered = tables(&ir).expect("a base without members shares no number");
    assert_eq!(
        numbered
            .numbers
            .number(super::module_slots::PlanKey::Installed(members[0])),
        Some(0)
    );
}

#[test]
fn a_value_classs_own_member_that_overrides_nothing_takes_no_table_slot() {
    // Every support unit that emits some of a value class's members must lay its table out
    // alike, so a member no one overrides is called directly and carries no slot.
    let mut plain = IrFile::default();
    let ordinary = class(&mut plain, "Box", "kotlin/Any", 0);
    add_method(
        &mut plain,
        ordinary,
        function("own", "Box", vec![], Ty::Int, false),
    );
    let mut value = IrFile::default();
    let boxed = class(&mut value, "Box", "kotlin/Any", 0);
    value.classes[boxed as usize].is_value = true;
    add_method(
        &mut value,
        boxed,
        function("own", "Box", vec![], Ty::Int, false),
    );
    let slots = |ir: &IrFile, class| tables(ir).expect("tables").table(class).vtable.len();
    assert_eq!(slots(&plain, ordinary), slots(&value, boxed) + 1);
}

#[test]
fn a_value_classs_member_implementing_a_dependency_interface_keeps_its_slot() {
    // `UIntArray.iterator` implements `Collection.iterator`, which the program names only by
    // an override edge: interface dispatch reaches the member through its slot.
    let mut value = IrFile::default();
    let boxed = class(&mut value, "Box", "kotlin/Any", 0);
    value.classes[boxed as usize].is_value = true;
    let own = add_method(
        &mut value,
        boxed,
        function("own", "Box", vec![], Ty::Int, false),
    );
    let implemented = add_method(
        &mut value,
        boxed,
        function("size", "Box", vec![], Ty::Int, false),
    );
    record_external_interface_override(&mut value, boxed, implemented);
    let tables = tables(&value).expect("tables");
    let vtable = &tables.table(boxed).vtable;
    assert_eq!(vtable.len(), 4);
    assert_eq!(vtable[3], Slot::Function(implemented));
    assert!(!vtable.contains(&Slot::Function(own)));
}

#[test]
fn an_inline_only_member_has_no_implementation_for_a_table_slot_to_name() {
    // A dependency inline member keeps its body as the template each call expands, and no target
    // emits a function for it, so its table entry is the abstract one rather than a function.
    let mut ir = IrFile::default();
    let queue = class(&mut ir, "Queue", "kotlin/Any", 0);
    let emitted = add_method(
        &mut ir,
        queue,
        function("size", "Queue", vec![], Ty::Int, false),
    );
    let inline = add_method(
        &mut ir,
        queue,
        function("withState", "Queue", vec![], Ty::Int, false),
    );
    ir.inline_only_fns.insert(inline);
    let table = tables(&ir).expect("tables");
    let vtable = &table.table(queue).vtable;
    assert!(vtable.contains(&Slot::Function(emitted)));
    assert!(vtable.contains(&Slot::Abstract));
    assert!(!vtable.contains(&Slot::Function(inline)));
}

#[test]
fn an_inline_only_member_of_an_open_class_is_never_dispatched_through_a_slot() {
    // Inline members are final: a call expands the body, whatever the modality of the class.
    let mut ir = IrFile::default();
    let queue = class(&mut ir, "Queue", "kotlin/Any", 0);
    let emitted = add_method(
        &mut ir,
        queue,
        function("size", "Queue", vec![], Ty::Int, false),
    );
    let inline = add_method(
        &mut ir,
        queue,
        function("withState", "Queue", vec![], Ty::Int, false),
    );
    ir.inline_only_fns.insert(inline);
    assert_eq!(ir.overridable_method(emitted), Some((queue, 0)));
    assert_eq!(ir.overridable_method(inline), None);
}

#[test]
fn an_inline_only_member_that_overrides_keeps_the_slot_it_overrides() {
    // An inline member may override (kotlinc accepts `override inline`). Its entry must not become
    // an abstract slot a call through the supertype would reach: it keeps naming the function, so
    // the missing body is declined where it is needed.
    let mut ir = IrFile::default();
    let base = class(&mut ir, "Base", "kotlin/Any", 0);
    let declared = add_method(
        &mut ir,
        base,
        function("withState", "Base", vec![], Ty::Int, false),
    );
    let derived = class(&mut ir, "Derived", "Base", 1);
    let inline = add_method(
        &mut ir,
        derived,
        function("withState", "Derived", vec![], Ty::Int, false),
    );
    record_override(&mut ir, derived, inline, declared);
    ir.inline_only_fns.insert(inline);
    let table = tables(&ir).expect("tables");
    let vtable = &table.table(derived).vtable;
    assert!(vtable.contains(&Slot::Function(inline)));
    assert!(!vtable.contains(&Slot::Function(declared)));
}

#[test]
fn a_private_member_a_plugin_adds_to_a_planned_class_is_called_directly() {
    // A private member is never overridden, so a method no declaration planned owns no slot; a
    // public one the plan misses is still refused.
    let planned = |private: bool| {
        let mut ir = IrFile::default();
        let owner = class(&mut ir, "Box", "kotlin/Any", 0);
        let own = add_method(
            &mut ir,
            owner,
            function("own", "Box", vec![], Ty::Int, false),
        );
        if private {
            ir.set_method_visibility(own, crate::types::Visibility::Private);
        }
        let plan = super::module_slots::ModuleSlotPlan::with_table(
            crate::types::type_name("Box"),
            super::module_slots::PlannedTable {
                superclass: None,
                inherited: 0,
                dependency: false,
                runtime_exception: false,
                entries: Vec::new(),
                slots: Default::default(),
                function_invokes: Vec::new(),
            },
        );
        build_numbered(
            &IntsAndReferences,
            &ir,
            &plan,
            None,
            &mut Default::default(),
            &|_| None,
        )
        .map(|_| ())
    };
    assert_eq!(planned(true), Ok(()));
    assert_eq!(
        planned(false),
        Err("a member its declaration does not plan (`Box.own`)".into())
    );
}

#[test]
fn a_laid_out_override_carried_differently_preserves_the_inherited_slot_with_a_declared_bridge() {
    use super::module_slots::PlanKey;
    use crate::fir::{ExternalCallableId, ResolvedFunctionOverrideTarget};

    let mut ir = IrFile::default();
    let custom = class(&mut ir, "Custom", "Base", 1);
    let owner = ir.classes[custom as usize].fq_name_id();
    let next = add_method(
        &mut ir,
        custom,
        function("next", "Custom", vec![], Ty::Nothing, false),
    );
    let base_next = ExternalCallableId::from_raw(77);
    ir.function_overrides
        .entry(owner)
        .or_default()
        .push(crate::ir::IrFunctionOverride {
            implementation: ResolvedFunctionOverrideTarget::Module(
                crate::fir::CallableId::from_raw(1077),
            ),
            implementation_function: Some(next),
            implementation_owner: owner,
            overridden: ResolvedFunctionOverrideTarget::External(base_next),
            overridden_owner: crate::types::type_name("Base"),
            overridden_semantic_role: None,
            collection_barrier: None,
            overridden_is_interface: false,
            name: "next".to_string(),
            declared_parameters: Vec::new(),
            declared_result: Ty::Int,
            applied_parameters: Vec::new(),
            applied_result: Ty::Int,
            implementation_parameters: Vec::new(),
            implementation_parameter_identities: Vec::new(),
            overridden_parameter_identities: Vec::new(),
            implementation_result: Ty::Nothing,
            suspend: false,
            has_kotlin_superclass_override: false,
            depth: 1,
        });
    let mut members = crate::fx_hash::HashMap::default();
    members.insert(PlanKey::DependencyCallable(base_next), ANY_SLOTS);
    let base = LaidOutSuperclass {
        slots: ANY_SLOTS + 1,
        members,
        ..Default::default()
    };
    let tables = build_numbered(
        &IntsAndReferences,
        &ir,
        &super::module_slots::ModuleSlotPlan::empty(),
        None,
        &mut Default::default(),
        &|name| (name == crate::types::type_name("Base")).then(|| base.clone()),
    )
    .expect("laid-out override with different carrier builds a DeclaredBridge");
    let table = tables.table(custom);
    assert_eq!(
        table.vtable,
        vec![
            Slot::Inherited { slot: 0 },
            Slot::Inherited { slot: 1 },
            Slot::Inherited { slot: 2 },
            Slot::DeclaredBridge {
                parameters: Box::new([]),
                result: Ty::Int,
                target_slot: Some(ANY_SLOTS + 1),
                target: next,
            },
            Slot::Function(next),
        ]
    );
    assert_eq!(
        tables.slot(custom, &SlotKey::Function(next)),
        Some(ANY_SLOTS + 1)
    );
}
