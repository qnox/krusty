//! The slots a class's interface-delegation forwarders stand at, by the interface members they
//! realize.
//!
//! A forwarder is a member of the class that delegates, so a subclass's override of the interface
//! member overrides the forwarder too: `class M(c: C) : D(c) { override fun f() }` over
//! `open class D(c: C) : C by c`. The override edge names the interface's declaration alone, for
//! the forwarder has none, so a table keeps here which slot each realized member has. A call
//! through `D` reads that slot and reaches the override.

use crate::fx_hash::HashMap;
use crate::types::Ty;

use super::module_slots::{PlanKey, PlannedSlot};
use super::{Representation, Slot};

/// Where a forwarder stands, and what it takes after its dispatch receiver and answers.
#[derive(Clone, Debug, PartialEq)]
pub struct ForwardedSlot {
    pub(crate) slot: u32,
    pub(crate) parameters: Box<[Ty]>,
    pub(crate) result: Ty,
}

impl ForwardedSlot {
    /// The property type the accessor carries: the getter's result, or the setter's last operand.
    fn accessor_value(&self, setter: bool) -> Ty {
        match self.parameters.last() {
            Some(&value) if setter => value,
            _ => self.result,
        }
    }
}

/// Each interface member a forwarder of the class, or of one it extends, realizes.
pub type ForwardedSlots = HashMap<PlanKey, ForwardedSlot>;

/// How the slots of the forwarders an override replaces are filled.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ReplacedForwarders {
    /// The slot the override itself takes: the first forwarder carrying values alike.
    pub(crate) replaced: Option<u32>,
    /// The forwarders that need a bridge wearing their own signature.
    pub(crate) bridged: Vec<ForwardedSlot>,
}

/// What an override of the interface members `overridden`, carrying `carriers`, does with the
/// forwarders that realize them. `own` is the slot the override already replaces, if any, and
/// `settled` says whether another override edge already filled a slot.
pub(crate) fn replaced_forwarders(
    representation: &dyn Representation,
    forwarded: &ForwardedSlots,
    overridden: impl Iterator<Item = PlanKey>,
    carriers: (&[Ty], Ty),
    own: Option<u32>,
    settled: &dyn Fn(u32) -> bool,
) -> ReplacedForwarders {
    replaced_slots(
        representation,
        overridden.filter_map(|member| forwarded.get(&member)),
        carriers,
        own,
        settled,
    )
}

/// As [`replaced_forwarders`], for the slots an override replaces.
pub(crate) fn replaced_slots<'s>(
    representation: &dyn Representation,
    overridden: impl Iterator<Item = &'s ForwardedSlot>,
    (parameters, result): (&[Ty], Ty),
    own: Option<u32>,
    settled: &dyn Fn(u32) -> bool,
) -> ReplacedForwarders {
    let mut answer = ReplacedForwarders::default();
    for forwarder in overridden {
        if settled(forwarder.slot)
            || own == Some(forwarder.slot)
            || answer.replaced == Some(forwarder.slot)
            || answer
                .bridged
                .iter()
                .any(|bridged| bridged.slot == forwarder.slot)
        {
            continue;
        }
        let alike = parameters.len() == forwarder.parameters.len()
            && parameters
                .iter()
                .zip(&forwarder.parameters)
                .all(|(&own, &declared)| representation.same(own, declared))
            && representation.same(result, forwarder.result);
        if alike && own.is_none() && answer.replaced.is_none() {
            answer.replaced = Some(forwarder.slot);
        } else {
            answer.bridged.push(forwarder.clone());
        }
    }
    answer
}

/// One side of a property override: the accessor's operands after its dispatch receiver (the
/// context parameters, then a member extension's receiver) and the property's type.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImplementedAccessor {
    pub(crate) operands: Vec<Ty>,
    pub(crate) value: Ty,
    pub(crate) setter: bool,
}

/// A bridge an overriding accessor leaves in a forwarder's slot.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ForwarderAccessorBridge {
    pub(crate) slot: u32,
    pub(crate) declared: Ty,
    pub(crate) implemented: Ty,
    pub(crate) operands: Vec<(Ty, Ty)>,
    /// What the forwarder takes after its dispatch receiver.
    pub(crate) parameters: Box<[Ty]>,
    pub(crate) setter: bool,
}

impl ForwarderAccessorBridge {
    /// The entry, forwarding to the accessor at `target_slot`.
    pub(crate) fn entry(self, target_slot: u32) -> Slot {
        Slot::AccessorBridge {
            declared: self.declared,
            implemented: self.implemented,
            operands: self.operands,
            setter: self.setter,
            target_slot,
        }
    }

    /// As [`Self::entry`], for a planned table.
    pub(crate) fn planned(self, target_slot: u32) -> PlannedSlot {
        PlannedSlot::AccessorBridge {
            declared: self.declared,
            implemented: self.implemented,
            operands: self.operands,
            parameters: self.parameters,
            setter: self.setter,
            target_slot,
        }
    }
}

/// As [`replaced_forwarders`], for an overriding property accessor.
pub(crate) fn replaced_accessor_forwarders(
    representation: &dyn Representation,
    forwarded: &ForwardedSlots,
    overridden: impl Iterator<Item = PlanKey>,
    implemented: &ImplementedAccessor,
    own: Option<u32>,
) -> (Option<u32>, Vec<ForwarderAccessorBridge>) {
    let parameters = implemented
        .operands
        .iter()
        .copied()
        .chain(implemented.setter.then_some(implemented.value))
        .collect::<Vec<_>>();
    let result = if implemented.setter {
        Ty::Unit
    } else {
        implemented.value
    };
    let forwarders = replaced_forwarders(
        representation,
        forwarded,
        overridden,
        (&parameters, result),
        own,
        &|_| false,
    );
    let bridged = forwarders
        .bridged
        .into_iter()
        .map(|forwarder| ForwarderAccessorBridge {
            slot: forwarder.slot,
            declared: forwarder.accessor_value(implemented.setter),
            implemented: implemented.value,
            operands: forwarder
                .parameters
                .iter()
                .copied()
                .zip(implemented.operands.iter().copied())
                .collect(),
            parameters: forwarder.parameters,
            setter: implemented.setter,
        })
        .collect();
    (forwarders.replaced, bridged)
}

#[cfg(test)]
mod tests {
    use super::super::tests::IntsAndReferences;
    use super::*;
    use crate::fir::CallableId;

    fn member(raw: u32) -> PlanKey {
        PlanKey::Callable(CallableId::from_raw(raw))
    }

    fn forwarded() -> ForwardedSlots {
        let at = |slot, result| ForwardedSlot {
            slot,
            parameters: Box::new([Ty::Int]),
            result,
        };
        [
            (member(0), at(3, Ty::Int)),
            // Two members one forwarder realizes.
            (member(1), at(3, Ty::Int)),
            (member(2), at(4, Ty::String)),
        ]
        .into_iter()
        .collect()
    }

    fn replace(members: &[u32], own: Option<u32>, settled: Option<u32>) -> (Option<u32>, Vec<u32>) {
        let answer = replaced_forwarders(
            &IntsAndReferences,
            &forwarded(),
            members.iter().map(|&raw| member(raw)),
            (&[Ty::Int], Ty::Int),
            own,
            &|slot| settled == Some(slot),
        );
        let bridged = answer.bridged.iter().map(|bridged| bridged.slot).collect();
        (answer.replaced, bridged)
    }

    #[test]
    fn an_override_takes_the_slot_of_a_forwarder_carrying_values_alike() {
        assert_eq!(replace(&[0, 1], None, None), (Some(3), vec![]));
        assert_eq!(replace(&[7], None, None), (None, vec![]));
    }

    #[test]
    fn a_forwarder_carrying_values_differently_takes_a_bridge() {
        assert_eq!(replace(&[2], None, None), (None, vec![4]));
        assert_eq!(replace(&[2, 0], None, None), (Some(3), vec![4]));
    }

    #[test]
    fn a_slot_a_class_member_already_settles_is_left_alone() {
        assert_eq!(replace(&[0], Some(3), None), (None, vec![]));
        assert_eq!(replace(&[0], None, Some(3)), (None, vec![]));
        assert_eq!(replace(&[0], Some(5), None), (None, vec![3]));
    }
}
