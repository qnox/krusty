//! JVM realization of source property initializer stores.
//!
//! Common IR retains every Kotlin initializer because targets such as JavaScript do not provide
//! JVM-style zero-initialized instance fields. This pass removes only the exact declaration stores
//! whose values the JVM supplies implicitly; later assignments to the same field remain observable.

use krusty::ir::{ExprId, IrExpr, IrFile, IrLocalPropertyLayout};

/// Select the JVM `@JvmField` storage realization for top-level declarations and
/// `companion { … }` block properties.
///
/// The package declaration carries the resolved annotation and stable property identity; the
/// common-IR layout carries that property's exact storage coordinate. Joining those identities
/// here avoids both syntax inspection and `(owner, name)` rebinding. A block property records
/// its own storage; its checked receiver is the class that declared the block, not an
/// extension receiver.
pub fn realize_top_level_jvm_fields(ir: &mut IrFile) {
    let block_fields = ir
        .companion_blocks
        .properties()
        .filter(|property| {
            crate::property_realizations::jvm_field_eligible(
                &property.annotations,
                property.visibility,
                property.flags,
                false,
                false,
            )
        })
        .filter_map(|property| property.storage)
        .collect::<Vec<_>>();
    for field in block_fields {
        ir.mark_jvm_field_static(field);
    }
    let fields = ir
        .package_properties
        .iter()
        .filter(|declaration| {
            crate::property_realizations::jvm_field_eligible(
                &declaration.annotations,
                declaration.visibility,
                declaration.flags,
                declaration.receiver.is_some(),
                !declaration.context_parameters.is_empty(),
            )
        })
        .filter_map(
            |declaration| match ir.local_property_layouts.get(&declaration.property) {
                Some(IrLocalPropertyLayout::TopLevelStorage { storage, .. }) => Some(*storage),
                Some(IrLocalPropertyLayout::TopLevelAccessor { .. }) | None => None,
                Some(
                    IrLocalPropertyLayout::Member { .. }
                    | IrLocalPropertyLayout::MemberExtension { .. },
                ) => unreachable!("a package property cannot have a member layout"),
            },
        )
        .collect::<Vec<_>>();
    for field in fields {
        ir.mark_jvm_field_static(field);
    }
}

/// Give each owner's delegated-property statics distinct JVM names.
///
/// Common lowering names every one `{property}$delegate`. Extension properties for different
/// receivers may share that property name, and so would share a field. kotlinc keeps the name
/// for the first declaration and numbers the rest `prop$delegate$1`, `prop$delegate$2`, … even
/// when the descriptors differ. A non-delegate static that already occupies the spelling counts.
pub fn realize_delegate_static_field_names(ir: &mut IrFile) {
    let delegates = ir
        .local_property_layouts
        .values()
        .filter_map(|layout| match layout {
            IrLocalPropertyLayout::TopLevelAccessor {
                delegate: Some(storage),
                ..
            } => Some(*storage),
            IrLocalPropertyLayout::TopLevelAccessor { delegate: None, .. }
            | IrLocalPropertyLayout::TopLevelStorage { .. }
            | IrLocalPropertyLayout::Member { .. }
            | IrLocalPropertyLayout::MemberExtension { .. } => None,
        })
        .collect::<krusty::fx_hash::HashSet<_>>();
    let mut used: krusty::fx_hash::HashMap<Option<krusty::types::TypeName>, Vec<String>> =
        krusty::fx_hash::HashMap::default();
    for index in 0..ir.statics.len() {
        // A delegate evaluated in place declares no field to name.
        if ir.is_retired_jvm_delegate_static(index as u32) {
            continue;
        }
        let owner = ir.statics[index].owner;
        let current = ir.static_field_jvm_name(index as u32).to_string();
        let bucket = used.entry(owner).or_default();
        let delegate = delegates.contains(&(index as u32));
        if !delegate || !bucket.iter().any(|name| name == &current) {
            bucket.push(current);
            continue;
        }
        let physical = (1usize..)
            .map(|suffix| format!("{current}${suffix}"))
            .find(|candidate| !bucket.iter().any(|name| name == candidate))
            .expect("an unused delegate-field suffix always exists");
        bucket.push(physical.clone());
        ir.set_jvm_static_field_name(index as u32, physical);
    }
}

/// Remove JVM-default declaration stores from constructor/init blocks.
///
/// The exact store identities come from common lowering. Matching only `(class, field, value)` would
/// also remove a later `init { property = 0 }`, which has different Kotlin semantics when a base
/// constructor has already dispatched to an override and written the field.
pub fn elide_default_property_stores(ir: &mut IrFile) {
    let elided: krusty::fx_hash::HashSet<ExprId> = ir
        .property_initializer_stores
        .iter()
        .copied()
        .filter(|&store| is_elided_initializer_store(ir, store))
        .collect();

    if elided.is_empty() {
        return;
    }
    for expression in &mut ir.exprs {
        if let IrExpr::Block { stmts, .. } = expression {
            stmts.retain(|statement| !elided.contains(statement));
        }
    }
}

/// Is `expression` a declaration's initializer store that writes only what the fresh field already
/// holds, and so must not be emitted?
///
/// `var x = 0` in a class body stores nothing: kotlinc omits an initializer that writes the value
/// the JVM's zero-filled field already holds. The omission is observable, not an optimization: a
/// base-class constructor that dispatches to an override runs BEFORE the subclass's initializers,
/// so a value it wrote through that override survives exactly because the declaration's own store
/// was never emitted. A later `init { x = 0 }` is a different statement with a different meaning,
/// which is why the store's exact identity comes from `property_initializer_stores` rather than
/// from its shape. The field's type is read after value-class carrier realization, so it is the
/// physical slot the JVM zero-fills.
fn is_elided_initializer_store(ir: &IrFile, expression: ExprId) -> bool {
    if !ir.property_initializer_stores.contains(&expression) {
        return false;
    }
    let (ty, value) = match ir.expr(expression) {
        IrExpr::SetField {
            class,
            index,
            value,
            ..
        } => (
            ir.classes[*class as usize].fields[*index as usize].ty,
            *value,
        ),
        // Companion storage realization preserves the declaration store's exact identity while
        // replacing its physical field with an outer static. It is still the same declaration
        // initializer, and the JVM supplies the same fresh zero for that static slot.
        IrExpr::SetStatic { index, value } => (ir.statics[*index as usize].ty, *value),
        _ => return false,
    };
    crate::fresh_storage::holds_fresh_value(ir, ty, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::IrConst;
    use krusty::types::Ty;

    #[test]
    fn removes_only_the_recorded_declaration_store() {
        let mut ir = IrFile::default();
        let mut holder = krusty::plugins::synthetic_class("fixture/Holder");
        holder
            .fields
            .push(krusty::ir::IrField::new("count".to_string(), Ty::Int));
        ir.add_class(holder);
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let declaration = ir.add_expr(IrExpr::SetField {
            receiver,
            class: 0,
            index: 0,
            value: zero,
        });
        let later_assignment = ir.add_expr(IrExpr::SetField {
            receiver,
            class: 0,
            index: 0,
            value: zero,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration, later_assignment],
            value: None,
        });
        ir.property_initializer_stores.insert(declaration);

        elide_default_property_stores(&mut ir);

        let IrExpr::Block { stmts, .. } = ir.expr(body) else {
            panic!("body must remain a block");
        };
        assert_eq!(stmts, &[later_assignment]);
    }

    /// A declaration's zero store into an `int` slot is elided; the same store into a boxed
    /// `Integer` slot is kept, since that slot's fresh value is `null`.
    #[test]
    fn a_boxed_slot_keeps_its_zero_store() {
        let mut ir = IrFile::default();
        let mut holder = krusty::plugins::synthetic_class("fixture/Holder");
        holder
            .fields
            .push(krusty::ir::IrField::new("count".to_string(), Ty::Int));
        holder.fields.push(krusty::ir::IrField::new(
            "boxed".to_string(),
            Ty::nullable(Ty::Int),
        ));
        ir.add_class(holder);
        let receiver = ir.add_expr(IrExpr::GetValue(0));
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let scalar = ir.add_expr(IrExpr::SetField {
            receiver,
            class: 0,
            index: 0,
            value: zero,
        });
        let boxed = ir.add_expr(IrExpr::SetField {
            receiver,
            class: 0,
            index: 1,
            value: zero,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![scalar, boxed],
            value: None,
        });
        ir.property_initializer_stores.insert(scalar);
        ir.property_initializer_stores.insert(boxed);

        elide_default_property_stores(&mut ir);

        let IrExpr::Block { stmts, .. } = ir.expr(body) else {
            panic!("body must remain a block");
        };
        assert_eq!(stmts, &[boxed]);
    }

    #[test]
    fn removes_a_recorded_default_store_after_companion_storage_becomes_static() {
        let mut ir = IrFile::default();
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        ir.statics.push(krusty::ir::IrStatic {
            name: "count".to_string(),
            ty: Ty::Int,
            init: None,
            is_var: true,
            is_const: false,
            is_lateinit: false,
            owner: None,
            visibility: krusty::types::Visibility::Private,
            erased_declared_ty: None,
            accessors: krusty::ir::IrStaticAccessors::ABSENT,
            line: 0,
            accessor_lines: krusty::ir::IrAccessorLines::default(),
            source_order: 0,
            property_delegate: false,
            deferred: false,
            phase: krusty::ir::IrStaticPhases::default(),
        });
        let declaration = ir.add_expr(IrExpr::SetStatic {
            index: 0,
            value: zero,
        });
        let body = ir.add_expr(IrExpr::Block {
            stmts: vec![declaration],
            value: None,
        });
        ir.property_initializer_stores.insert(declaration);

        elide_default_property_stores(&mut ir);

        let IrExpr::Block { stmts, .. } = ir.expr(body) else {
            panic!("body must remain a block");
        };
        assert!(stmts.is_empty());
    }
}
