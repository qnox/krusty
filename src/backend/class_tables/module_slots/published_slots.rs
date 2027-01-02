//! Rebind selected dependency declarations onto an already-emitted physical slot inventory.

use super::super::super::interface_identity::{member_identity, property_member_identity};
use super::super::super::CheckedBackendCallables;
use super::super::{FunctionInvoke, ANY_SLOTS};
use super::*;

/// Ty-free producer evidence. Unknown consumer declarations retain their physical inherited slots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublishedClassSlots {
    pub count: u32,
    pub declarations: HashMap<Vec<u8>, u32>,
    /// The function types the class implements, by the slot of each one's bridge.
    pub function_invokes: Vec<FunctionInvoke>,
}

pub(super) fn bind(
    classes: &ModuleClasses,
    representation: &dyn Representation,
    declarations: &CheckedBackendCallables,
    published: &dyn Fn(TypeName) -> Result<Option<PublishedClassSlots>, Unsupported>,
) -> HashMap<TypeName, Result<PlannedTable, Unsupported>> {
    let mut tables = HashMap::default();
    for (name, class) in classes.iter() {
        if !class.dependency || representation.owns_base(name) {
            continue;
        }
        match published(name) {
            Ok(Some(layout)) => {
                tables.insert(
                    name,
                    lineage(classes, name, representation)
                        .and_then(|lineage| table(&lineage, representation, declarations, &layout)),
                );
            }
            Err(reason) => {
                tables.insert(name, Err(reason));
            }
            Ok(None) => {
                tables.insert(
                    name,
                    Err("a dependency class without its published physical slot inventory".into()),
                );
            }
        }
    }
    tables
}

/// Rebind declarations already selected in every ancestor header, including members a direct
/// parent merely inherits. Physical slot identities remain those published by that parent.
fn lineage<'a>(
    classes: &'a ModuleClasses,
    mut name: TypeName,
    representation: &dyn Representation,
) -> Result<Vec<&'a ModuleClass>, Unsupported> {
    let mut chain = Vec::new();
    let mut seen = HashSet::default();
    loop {
        if !seen.insert(name) {
            return Err("a cycle in published dependency class headers".into());
        }
        let class = classes
            .class(name)
            .ok_or("a published superclass without its selected header")?;
        chain.push(class);
        match class.superclass {
            Some(parent) if !representation.owns_base(parent) => name = parent,
            _ => return Ok(chain),
        }
    }
}

/// The `kotlin.Any` slot the dependency function `key` names overrides, by the override edges its
/// provider's headers select.
fn overridden_any_slot(classes: &[&ModuleClass], key: PlanKey) -> Option<u32> {
    let PlanKey::DependencyCallable(callable) = key else {
        return None;
    };
    classes
        .iter()
        .flat_map(|class| class.function_overrides.iter())
        .filter(|edge| edge.implementation == ResolvedFunctionOverrideTarget::External(callable))
        .find_map(|edge| edge.any_member.map(AnyMember::slot))
}

/// The slot a published member occupies that the dependency declaration `key` is overridden by,
/// through the override edges the chain's headers select, however many classes apart the two sit.
/// `budget` bounds the walk by the chain's length, so a malformed cycle ends it.
fn overrider_slot(
    classes: &[&ModuleClass],
    declarations: &CheckedBackendCallables,
    physical: &PublishedClassSlots,
    key: PlanKey,
    budget: usize,
) -> Option<u32> {
    let budget = budget.checked_sub(1)?;
    let published = |identity: Option<Vec<u8>>| {
        identity.and_then(|identity| physical.declarations.get(&identity).copied())
    };
    let implementations: Vec<PlanKey> = match key {
        PlanKey::DependencyCallable(callable) => {
            let overridden = ResolvedFunctionOverrideTarget::External(callable);
            classes
                .iter()
                .flat_map(|class| class.function_overrides.iter())
                .filter(|edge| edge.overridden == overridden)
                .map(|edge| PlanKey::function(edge.implementation))
                .collect()
        }
        PlanKey::DependencyGetter(getter) | PlanKey::DependencySetter(getter) => {
            let setter = matches!(key, PlanKey::DependencySetter(_));
            let overridden = ResolvedPropertyOverrideTarget::External(getter);
            classes
                .iter()
                .flat_map(|class| class.property_overrides.iter())
                .filter(|edge| edge.overridden == overridden)
                .map(|edge| PlanKey::accessor(edge.implementation, setter))
                .collect()
        }
        _ => Vec::new(),
    };
    implementations.into_iter().find_map(|implementation| {
        let identity = match implementation {
            PlanKey::DependencyCallable(callable) => declarations
                .declaration_identity(callable)
                .map(member_identity),
            PlanKey::DependencyGetter(getter) => declarations
                .declaration_identity(getter)
                .and_then(|declaration| property_member_identity(declaration, false)),
            PlanKey::DependencySetter(getter) => declarations
                .declaration_identity(getter)
                .and_then(|declaration| property_member_identity(declaration, true)),
            _ => None,
        };
        published(identity)
            .or_else(|| overrider_slot(classes, declarations, physical, implementation, budget))
    })
}

fn table(
    classes: &[&ModuleClass],
    representation: &dyn Representation,
    declarations: &CheckedBackendCallables,
    physical: &PublishedClassSlots,
) -> Result<PlannedTable, Unsupported> {
    if physical.count < ANY_SLOTS {
        return Err("a published class table missing its common prefix".into());
    }
    let mut entries = (0..physical.count)
        .map(|slot| PlannedSlot::Inherited { slot })
        .collect::<Vec<_>>();
    for member in AnyMember::ALL {
        entries[member.slot() as usize] = PlannedSlot::Any(member);
    }
    let mut slots = HashMap::default();
    let mut frames: HashMap<u32, (Box<[Ty]>, Ty)> = HashMap::default();
    for member in classes.iter().flat_map(|class| class.members.iter()) {
        let members = match member {
            ModuleMember::Function {
                callable,
                parameters,
                result,
                suspend,
            } => {
                let ResolvedFunctionOverrideTarget::External(identity) = callable else {
                    return Err("a dependency table containing a source callable identity".into());
                };
                let declaration = declarations
                    .declaration_identity(*identity)
                    .ok_or("an inherited method without its frozen declaration identity")?;
                vec![(
                    PlanKey::function(*callable),
                    member_identity(declaration),
                    carried(parameters, *result, *suspend),
                )]
            }
            ModuleMember::Property {
                property,
                accessor_parameters,
                value,
                getter_value,
                getter,
                setter,
            } => {
                let ResolvedPropertyOverrideTarget::External(identity) = property else {
                    return Err("a dependency table containing a source property identity".into());
                };
                let declaration = declarations
                    .declaration_identity(*identity)
                    .ok_or("an inherited property without its frozen getter identity")?;
                let mut members = Vec::new();
                if *getter {
                    members.push((
                        PlanKey::accessor(*property, false),
                        property_member_identity(declaration, false)
                            .ok_or("an inherited getter without accessor identity")?,
                        (accessor_parameters.clone(), *getter_value),
                    ));
                }
                if *setter {
                    members.push((
                        PlanKey::accessor(*property, true),
                        property_member_identity(declaration, true)
                            .ok_or("an inherited setter without accessor identity")?,
                        (
                            accessor_parameters
                                .iter()
                                .copied()
                                .chain([*value])
                                .collect(),
                            Ty::Unit,
                        ),
                    ));
                }
                members
            }
        };
        for (key, identity, frame) in members {
            // A member that overrides `equals`, `hashCode` or `toString` occupies the fixed
            // `kotlin.Any` slot its provider's override edge names; a value class publishes no
            // declaration of its own for them. Every other member takes its published slot.
            let slot = match overridden_any_slot(classes, key) {
                Some(slot) => slot,
                None => match physical.declarations.get(&identity) {
                    Some(slot) => *slot,
                    // A declaration a class further down the chain overrides shares that
                    // member's slot, yet the producer publishes only the member it declares.
                    None => overrider_slot(classes, declarations, physical, key, classes.len())
                        .ok_or("an inherited declaration without its producer slot binding")?,
                },
            };
            let entry = entries
                .get_mut(slot as usize)
                .ok_or("a published member slot outside its class table")?;
            if let Some(previous) = frames.get(&slot) {
                if previous.0.len() != frame.0.len()
                    || !previous
                        .0
                        .iter()
                        .zip(frame.0.iter())
                        .all(|(&a, &b)| representation.same(a, b))
                    || !representation.same(previous.1, frame.1)
                {
                    return Err(
                        "conflicting declaration frames for one physical inherited slot".into(),
                    );
                }
            } else {
                frames.insert(slot, frame);
                *entry = PlannedSlot::Member(key);
            }
            if let Some(previous) = slots.insert(key, slot) {
                if previous != slot {
                    return Err(
                        "a dependency declaration assigned conflicting inherited slots".into(),
                    );
                }
            }
        }
    }
    Ok(PlannedTable {
        superclass: None,
        inherited: 0,
        dependency: true,
        runtime_exception: false,
        entries,
        slots,
        forwarded_slots: HashMap::default(),
        function_invokes: physical.function_invokes.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Exact;
    impl Representation for Exact {
        fn same(&self, a: Ty, b: Ty) -> bool {
            a == b
        }
        fn owns_base(&self, _: TypeName) -> bool {
            false
        }
    }

    fn imported_class() -> ModuleClass {
        ModuleClass {
            superclass: None,
            dependency: true,
            function_type_arities: Box::default(),
            members: Box::default(),
            function_overrides: Box::default(),
            property_overrides: Box::default(),
            forwarders: Box::default(),
        }
    }

    #[test]
    fn unprojected_producer_members_keep_their_physical_slots() {
        // Provider headers may omit final members. Their slots must still precede new
        // consumer overrides/members, and retain the producer's exact physical signatures.
        let physical = PublishedClassSlots {
            count: 9,
            declarations: HashMap::default(),
            function_invokes: Vec::new(),
        };
        let planned = table(
            &[&imported_class()],
            &Exact,
            &CheckedBackendCallables::default(),
            &physical,
        )
        .unwrap();
        assert_eq!(planned.entries.len(), 9);
        for slot in ANY_SLOTS..9 {
            assert!(
                matches!(planned.entries[slot as usize], PlannedSlot::Inherited { slot: actual } if actual == slot)
            );
        }
        assert!(planned.slots.is_empty());
    }

    #[test]
    fn incomplete_physical_prefix_is_rejected() {
        let physical = PublishedClassSlots {
            count: ANY_SLOTS - 1,
            declarations: HashMap::default(),
            function_invokes: Vec::new(),
        };
        assert!(table(
            &[&imported_class()],
            &Exact,
            &CheckedBackendCallables::default(),
            &physical
        )
        .is_err());
    }

    #[test]
    fn imported_member_cannot_bind_without_its_frozen_identity() {
        let mut class = imported_class();
        class.members = vec![ModuleMember::Function {
            callable: ResolvedFunctionOverrideTarget::External(ExternalCallableId::from_raw(7)),
            parameters: Box::default(),
            result: Ty::Unit,
            suspend: false,
        }]
        .into_boxed_slice();
        let physical = PublishedClassSlots {
            count: 9,
            declarations: HashMap::default(),
            function_invokes: Vec::new(),
        };
        assert!(table(
            &[&class],
            &Exact,
            &CheckedBackendCallables::default(),
            &physical
        )
        .is_err());
    }
}
