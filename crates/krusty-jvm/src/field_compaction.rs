//! Removing instance fields a JVM storage realization retired.
//!
//! A class's fields are addressed by index everywhere: field operations, the property declarations
//! that own them, and their checked layouts. A pass that moves or drops storage (companion
//! hoisting, an in-place delegate) first rewrites every operation on the retired field, then
//! compacts the table here so the surviving fields keep exactly the identity they had.

use krusty::fx_hash::{HashMap, HashSet};

use krusty::ir::{ClassId, IrExpr, IrFile};

/// Drop each class's `removed` fields and retarget every surviving field index. Every operation on
/// a removed field must already have been rewritten; one that survives is a broken realization.
pub(crate) fn remove_fields(ir: &mut IrFile, removed: &HashMap<ClassId, HashSet<u32>>) {
    let mut remaps = HashMap::<ClassId, Vec<Option<u32>>>::default();
    for (&class, fields_removed) in removed {
        let fields = std::mem::take(&mut ir.classes[class as usize].fields);
        let mut retained = Vec::with_capacity(fields.len());
        let mut remap = Vec::with_capacity(fields.len());
        for (old, field) in fields.into_iter().enumerate() {
            if fields_removed.contains(&(old as u32)) {
                remap.push(None);
            } else {
                remap.push(Some(retained.len() as u32));
                retained.push(field);
            }
        }
        ir.classes[class as usize].fields = retained;
        remaps.insert(class, remap);
    }
    for expression in &mut ir.exprs {
        match expression {
            IrExpr::GetField { class, index, .. }
            | IrExpr::SetField { class, index, .. }
            | IrExpr::LateinitInitialized { class, index, .. } => {
                if let Some(remap) = remaps.get(class) {
                    *index = remap[*index as usize]
                        .expect("a retired field's operations are rewritten before compaction");
                }
            }
            _ => {}
        }
    }
    retarget_surviving_field_indices(ir, &remaps);
}

/// A property that keeps its storage still names its field after siblings are removed.
///
/// Expression field operations are retargeted with the table; the declaration's own field index is
/// a separate identity and moves with them. A `var` that only customizes its setter synthesizes its
/// default getter from that index, so the getter still addresses the field the setter writes.
fn retarget_surviving_field_indices(ir: &mut IrFile, remaps: &HashMap<ClassId, Vec<Option<u32>>>) {
    for (&class, remap) in remaps {
        let ir_class = &mut ir.classes[class as usize];
        for property in &mut ir_class.properties {
            property.backing_field = retarget_field_index(remap, property.backing_field);
            property.delegate_field = retarget_field_index(remap, property.delegate_field);
        }
        for argument in &mut ir_class.ctor_args {
            if let Some(old) = argument.field_index {
                let next = remap[old as usize];
                argument.field_index = next;
                if next.is_none() {
                    argument.is_field = false;
                }
            }
        }
        ir_class.pre_super_param_fields.retain_mut(|(_, field)| {
            let Some(next) = remap[*field as usize] else {
                return false;
            };
            *field = next;
            true
        });
        let owner = ir_class.fq_name;
        if let Some(properties) = ir.member_ext_props.get_mut(&owner) {
            for property in properties {
                property.delegate_field = retarget_field_index(remap, property.delegate_field);
            }
        }
    }
    for layout in ir.local_property_layouts.values_mut() {
        if let krusty::ir::IrLocalPropertyLayout::Member {
            class,
            backing_field,
            ..
        } = layout
        {
            if let Some(remap) = remaps.get(class) {
                *backing_field = retarget_field_index(remap, *backing_field);
            }
        }
    }
}

fn retarget_field_index(remap: &[Option<u32>], index: Option<u32>) -> Option<u32> {
    index.and_then(|index| remap[index as usize])
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrClass, IrCtorArg, IrCtorParameterProvenance, IrExpr, IrField};
    use krusty::types::{type_name, ContextParameterKind, Ty};

    #[test]
    fn removing_leading_field_retargets_constructor_and_expression_indices() {
        let mut ir = IrFile::default();
        let mut class = IrClass::synthetic(type_name("Outer$Inner"));
        class.fields = vec![
            IrField::new("s$delegate".into(), Ty::obj("Outer")),
            IrField::new("this$0".into(), Ty::obj("Outer")),
        ];
        class.ctor_args = vec![IrCtorArg {
            name: None,
            context_kind: ContextParameterKind::None,
            ty: Ty::obj("Outer"),
            declared_ty: None,
            is_field: true,
            field_index: Some(1),
            has_default: false,
            is_vararg: false,
            type_param: None,
            check: None,
            anonymous_super_forward: None,
            capture: None,
            provenance: IrCtorParameterProvenance::EnclosingInstance,
            capture_identity: None,
        }];
        class.pre_super_param_fields = vec![(1, 1)];
        let class_id = ir.add_class(class);
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::GetField {
            receiver,
            class: class_id,
            index: 1,
        });

        let removed = HashMap::from_iter([(class_id, HashSet::from_iter([0]))]);
        remove_fields(&mut ir, &removed);

        let updated = &ir.classes[class_id as usize];
        assert_eq!(updated.fields.len(), 1);
        assert_eq!(updated.fields[0].name, "this$0");
        assert_eq!(updated.ctor_args[0].field_index, Some(0));
        assert!(updated.ctor_args[0].is_field);
        assert_eq!(updated.pre_super_param_fields, vec![(1, 0)]);
        assert!(matches!(
            ir.expr(read),
            IrExpr::GetField { class, index: 0, .. } if *class == class_id
        ));
    }
}
