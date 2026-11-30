//! How a read or write of a class's own property is carried out, for every target that lays its
//! classes out itself.
//!
//! The rule is the one the tables already encode: a property that dispatches (it is `open`,
//! overrides one, or implements an interface's) goes through its accessor slot; any other one
//! calls its declared accessor directly, and one without a declared accessor reads or writes its
//! backing field. A value class's properties are final: they never dispatch, whatever slot an
//! interface it implements gave them. What a slot physically is stays the target's, which is why
//! the slot lookup is the caller's.

use crate::fir::ResolvedPropertyOverrideTarget;
use crate::ir::{ClassId, FunId, IrFile};

use super::{local_property_target, SlotKey};

/// The accessor of a property an access goes through.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessorRole {
    Getter,
    Setter,
}

/// How one access to a class's property is carried out. `D` is the target's dispatch record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemberPropertyAccess<D> {
    /// Through the accessor's table slot, on the receiver's own class.
    Dispatch(D),
    /// A direct call of the declared accessor.
    Accessor(FunId),
    /// The property's backing field, by its index in the class's fields.
    Field(u32),
}

/// How an access of `role` to property `index` of `class` is carried out, or `None` for a
/// property with neither a dispatched or declared accessor nor storage for it. `slot` answers
/// which table entry, if any, a key dispatches through.
pub fn member_property_access<D>(
    ir: &IrFile,
    class: ClassId,
    index: usize,
    role: AccessorRole,
    slot: impl FnOnce(&SlotKey) -> Option<D>,
) -> Option<MemberPropertyAccess<D>> {
    let property = ir.classes[class as usize].properties.get(index)?;
    let dispatched = local_property_target(ir, class, index)
        .and_then(|target| dispatched_accessor(ir, class, target, role, slot));
    if let Some(dispatch) = dispatched {
        return Some(MemberPropertyAccess::Dispatch(dispatch));
    }
    let accessor = match role {
        AccessorRole::Getter => property.getter,
        AccessorRole::Setter => property.setter,
    };
    if let Some(accessor) = accessor {
        return Some(MemberPropertyAccess::Accessor(accessor));
    }
    property.backing_field.map(MemberPropertyAccess::Field)
}

/// The slot an access of `role` to property `target`, on a receiver of `class`, dispatches
/// through, or `None` when it calls the accessor directly. A value class's properties are final, so
/// they never dispatch. This is the one place that decides it, for a class's own properties
/// ([`member_property_access`]) and for its member extension and context-parameter properties
/// alike.
pub fn dispatched_accessor<D>(
    ir: &IrFile,
    class: ClassId,
    target: ResolvedPropertyOverrideTarget,
    role: AccessorRole,
    slot: impl FnOnce(&SlotKey) -> Option<D>,
) -> Option<D> {
    if ir.classes[class as usize].is_value {
        return None;
    }
    slot(&match role {
        AccessorRole::Getter => SlotKey::Getter(target),
        AccessorRole::Setter => SlotKey::Setter(target),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::PropertyId;
    use crate::ir::IrLocalPropertyLayout;
    use crate::types::Ty;

    use super::super::fixtures::{add_method, class, field, function, stored_property};

    /// A class `Box` with one `Int` property backed by field 0, optionally with a declared getter
    /// and a layout identity that makes it dispatch.
    fn boxed(getter: bool, dispatches: bool) -> (IrFile, ClassId, Option<FunId>) {
        let mut ir = IrFile::default();
        let owner = class(&mut ir, "Box", "kotlin/Any", 0);
        ir.classes[owner as usize].fields = vec![field("value", Ty::Int)];
        let mut property = stored_property("value", Ty::Int, 0);
        let accessor = getter.then(|| {
            add_method(
                &mut ir,
                owner,
                function("getValue", "Box", Vec::new(), Ty::Int, false),
            )
        });
        property.getter = accessor;
        ir.classes[owner as usize].properties.push(property);
        if dispatches {
            ir.local_property_layouts.insert(
                PropertyId::from_raw(7),
                IrLocalPropertyLayout::Member {
                    class: owner,
                    owner: crate::types::type_name("Box"),
                    backing_field: Some(0),
                    getter: accessor,
                    setter: None,
                    interface: false,
                    name: "value".to_string(),
                    ty: Ty::Int,
                    mutable: false,
                    private: false,
                    context_parameters: Vec::new(),
                    property: 0,
                },
            );
        }
        (ir, owner, accessor)
    }

    fn slot(key: &SlotKey) -> Option<SlotKey> {
        Some(key.clone())
    }

    #[test]
    fn a_property_with_a_slot_dispatches_through_its_accessor_slot() {
        let (ir, owner, _) = boxed(true, true);
        let target = local_property_target(&ir, owner, 0).expect("a dispatch target");
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Getter, slot),
            Some(MemberPropertyAccess::Dispatch(SlotKey::Getter(target)))
        );
    }

    #[test]
    fn a_property_without_a_slot_calls_its_declared_accessor() {
        let (ir, owner, getter) = boxed(true, true);
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Getter, |_| None::<()>),
            Some(MemberPropertyAccess::Accessor(getter.expect("a getter")))
        );
    }

    #[test]
    fn a_property_without_an_accessor_uses_its_backing_field() {
        let (ir, owner, _) = boxed(false, false);
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Setter, slot),
            Some(MemberPropertyAccess::Field(0))
        );
    }

    #[test]
    fn a_value_classs_property_never_dispatches() {
        let (mut ir, owner, getter) = boxed(true, true);
        ir.classes[owner as usize].is_value = true;
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Getter, slot),
            Some(MemberPropertyAccess::Accessor(getter.expect("a getter")))
        );
    }

    #[test]
    fn a_missing_property_has_no_access() {
        let (ir, owner, _) = boxed(false, false);
        assert_eq!(
            member_property_access(&ir, owner, 1, AccessorRole::Getter, slot),
            None
        );
    }
}
