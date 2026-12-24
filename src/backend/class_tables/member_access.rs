//! How a read or write of a class's own property is carried out, for every target that lays its
//! classes out itself.
//!
//! Whether an access dispatches is the checker's decision, recorded on the declaration
//! ([`crate::ir::IrProperty::dispatched`], and on a member extension's layout): such an access
//! goes through its accessor slot; any other one calls its declared accessor directly, and one
//! without a declared accessor reads or writes its backing field. What a slot physically is stays
//! the target's, which is why the slot lookup is the caller's.

use crate::ir::{ClassId, FunId, IrFile, IrLocalPropertyLayout, IrPropertyImplementation};

use super::{local_property_target, SlotKey};

/// The accessor of a property an access goes through.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessorRole {
    Getter,
    Setter,
}

impl AccessorRole {
    /// The table key of this accessor of `target`.
    pub fn key(self, target: impl Into<IrPropertyImplementation>) -> SlotKey {
        match (self, target.into()) {
            (Self::Getter, IrPropertyImplementation::Checked(target)) => SlotKey::Getter(target),
            (Self::Setter, IrPropertyImplementation::Checked(target)) => SlotKey::Setter(target),
            (Self::Getter, IrPropertyImplementation::Lexical { owner, property }) => {
                SlotKey::LexicalGetter { owner, property }
            }
            (Self::Setter, IrPropertyImplementation::Lexical { owner, property }) => {
                SlotKey::LexicalSetter { owner, property }
            }
        }
    }
}

impl SlotKey {
    pub(super) fn property_implementation(&self) -> Option<(IrPropertyImplementation, bool)> {
        Some(match *self {
            Self::Getter(target) => (target.into(), false),
            Self::Setter(target) => (target.into(), true),
            Self::LexicalGetter { owner, property } => {
                (IrPropertyImplementation::Lexical { owner, property }, false)
            }
            Self::LexicalSetter { owner, property } => {
                (IrPropertyImplementation::Lexical { owner, property }, true)
            }
            _ => return None,
        })
    }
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
/// dispatched property the target's table has no slot for, or one with neither a declared
/// accessor nor storage. `slot` answers which table entry a key dispatches through.
pub fn member_property_access<D>(
    ir: &IrFile,
    class: ClassId,
    index: usize,
    role: AccessorRole,
    slot: impl FnOnce(&SlotKey) -> Option<D>,
) -> Option<MemberPropertyAccess<D>> {
    let property = ir.classes[class as usize].properties.get(index)?;
    if property.dispatched {
        let target = local_property_target(ir, class, index)?;
        return slot(&role.key(target)).map(MemberPropertyAccess::Dispatch);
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

/// Whether an access to the receiver property `layout` describes (a member extension, or a
/// member with context parameters) dispatches, as the checker recorded it.
pub fn receiver_property_dispatches(ir: &IrFile, layout: &IrLocalPropertyLayout) -> bool {
    match layout {
        IrLocalPropertyLayout::MemberExtension { dispatched, .. } => *dispatched,
        IrLocalPropertyLayout::Member {
            class, property, ..
        } => ir.classes[*class as usize]
            .properties
            .get(*property as usize)
            .is_some_and(|property| property.dispatched),
        IrLocalPropertyLayout::TopLevelStorage { .. }
        | IrLocalPropertyLayout::TopLevelAccessor { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::PropertyId;
    use crate::types::Ty;

    use super::super::fixtures::{add_method, class, field, function, stored_property};

    /// A class `Box` with one `Int` property backed by field 0, optionally with a declared getter,
    /// that the checker recorded as dispatching or not.
    fn boxed(getter: bool, dispatched: bool) -> (IrFile, ClassId, Option<FunId>) {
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
        property.dispatched = dispatched;
        ir.classes[owner as usize].properties.push(property);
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
        (ir, owner, accessor)
    }

    fn slot(key: &SlotKey) -> Option<SlotKey> {
        Some(key.clone())
    }

    #[test]
    fn a_dispatched_property_goes_through_its_accessor_slot() {
        let (ir, owner, _) = boxed(true, true);
        let target = local_property_target(&ir, owner, 0).expect("a dispatch target");
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Getter, slot),
            Some(MemberPropertyAccess::Dispatch(
                AccessorRole::Getter.key(target)
            ))
        );
    }

    #[test]
    fn a_dispatched_property_the_table_has_no_slot_for_has_no_access() {
        let (ir, owner, _) = boxed(true, true);
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Getter, |_| None::<()>),
            None
        );
    }

    #[test]
    fn a_final_property_calls_its_declared_accessor_whatever_slot_it_has() {
        let (ir, owner, getter) = boxed(true, false);
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Getter, slot),
            Some(MemberPropertyAccess::Accessor(getter.expect("a getter")))
        );
    }

    #[test]
    fn a_final_property_without_an_accessor_uses_its_backing_field() {
        let (ir, owner, _) = boxed(false, false);
        assert_eq!(
            member_property_access(&ir, owner, 0, AccessorRole::Setter, slot),
            Some(MemberPropertyAccess::Field(0))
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

    #[test]
    fn a_receiver_property_dispatches_as_its_declaration_recorded() {
        let (mut ir, owner, _) = boxed(true, true);
        let layout = ir.local_property_layouts[&PropertyId::from_raw(7)].clone();
        assert!(receiver_property_dispatches(&ir, &layout));
        ir.classes[owner as usize].properties[0].dispatched = false;
        assert!(!receiver_property_dispatches(&ir, &layout));
    }
}
