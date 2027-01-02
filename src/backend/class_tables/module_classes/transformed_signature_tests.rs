use super::super::module_slots::{ModuleSlotPlan, PlanKey, PlannedSignature};
use super::super::Representation;
use super::*;

struct Identical;

impl Representation for Identical {
    fn same(&self, left: Ty, right: Ty) -> bool {
        left == right
    }

    fn owns_base(&self, _: TypeName) -> bool {
        false
    }
}

#[test]
fn a_plugin_extended_member_is_planned_with_the_parameters_its_function_takes() {
    let callable = CallableId::from_raw(7);
    let composer = Ty::nullable(Ty::obj("androidx/compose/runtime/Composer"));
    let mut classes = ModuleClasses::default();
    classes.classes.insert(
        TypeName::from("Printer"),
        ModuleClass {
            dependency: false,
            superclass: None,
            function_type_arities: Box::default(),
            members: vec![ModuleMember::Function {
                callable: ResolvedFunctionOverrideTarget::Module(callable),
                parameters: vec![Ty::String].into_boxed_slice(),
                result: Ty::Unit,
                suspend: false,
            }]
            .into_boxed_slice(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::default(),
        },
    );
    classes.set_transformed_signature(callable, &[Ty::String, composer, Ty::Int], Ty::Unit);
    let plan = ModuleSlotPlan::build(&classes, &Identical);
    let table = plan.table(TypeName::from("Printer")).unwrap().unwrap();
    let slot = table.slots[&PlanKey::function(ResolvedFunctionOverrideTarget::Module(callable))];
    assert_eq!(
        plan.slot_signature(table, slot),
        Some(PlannedSignature::Member {
            parameters: &[Ty::String, composer, Ty::Int],
            result: Ty::Unit,
        })
    );
}
