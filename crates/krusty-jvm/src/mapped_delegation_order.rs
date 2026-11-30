//! The member order of a delegation to a mutable mapped collection interface.
//!
//! kotlinc writes the forwarders of `class C : MutableList<T> by d` in two runs: the members
//! `MutableList` itself declares, in its declaration order, then the members it inherits, in the
//! order of the mapped Java class (`java.util.List`) that realizes it. A read-only face
//! (`List<T> by d`) has no such second run; its members stay in the Kotlin declaration order. The
//! Java order is a platform fact, read here from the class file, so common resolution never sees it.

use krusty::fx_hash::HashMap;
use krusty::ir::{IrClass, IrFile};
use krusty::jvm::classpath::Classpath;
use krusty::jvm::jvm_class_map::{jvm_collection_to_kotlin_mutable_type_name, to_jvm_type_name};
use krusty::types::TypeName;

/// Where each forwarder of a mutable mapped delegation stands among its delegation's members.
#[derive(Default)]
pub(crate) struct MappedDelegationOrder {
    ranks: HashMap<u32, (u32, usize)>,
}

/// Rank every forwarder of a delegation whose interface is a mutable mapped collection face:
/// `0` for a member the Kotlin interface declares, else one past the member's place in the Java class.
/// A member the Java class has no method for follows the ones it has.
pub(crate) fn select(ir: &IrFile, classpath: &Classpath) -> MappedDelegationOrder {
    let mut java_positions: HashMap<TypeName, HashMap<String, usize>> = HashMap::default();
    let mut declared_names: HashMap<TypeName, krusty::fx_hash::HashSet<String>> =
        HashMap::default();
    let mut plan = MappedDelegationOrder::default();
    for class in &ir.classes {
        for &function in &class.methods {
            let Some(origin) = ir.interface_delegation_origins.get(&function) else {
                continue;
            };
            let java = to_jvm_type_name(origin.interface);
            if jvm_collection_to_kotlin_mutable_type_name(java) != Some(origin.interface) {
                continue;
            }
            let declared = declared_names.entry(origin.interface).or_insert_with(|| {
                classpath
                    .decoded_builtin_members_name(origin.interface)
                    .into_iter()
                    .map(|member| member.source_name)
                    .collect()
            });
            let name = member_name(ir, class, function);
            let rank = if name.is_some_and(|name| declared.contains(name)) {
                0
            } else {
                let positions = java_positions.entry(java).or_insert_with(|| {
                    let mut positions = HashMap::default();
                    if let Some(info) = classpath.find_name(java) {
                        for (position, method) in info.methods.iter().enumerate() {
                            positions.entry(method.name.clone()).or_insert(position);
                        }
                    }
                    positions
                });
                1 + name
                    .and_then(|name| positions.get(name).copied())
                    .unwrap_or(usize::MAX - 1)
            };
            plan.ranks.insert(function, (origin.delegation, rank));
        }
    }
    plan
}

/// The Kotlin name of the member a forwarder realizes: a function's own name, or the property an
/// accessor belongs to.
fn member_name<'a>(ir: &'a IrFile, class: &'a IrClass, function: u32) -> Option<&'a str> {
    match class
        .properties
        .iter()
        .find(|property| property.getter == Some(function) || property.setter == Some(function))
    {
        Some(property) => Some(property.name.as_str()),
        None => ir.functions.get(function as usize).map(|f| f.name.as_str()),
    }
}

impl MappedDelegationOrder {
    /// The delegation a forwarder belongs to and its place within the delegation's members.
    pub(crate) fn rank(&self, function: u32) -> Option<(u32, usize)> {
        self.ranks.get(&function).copied()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ranks.is_empty()
    }

    /// Reorder the ranked items of `items` among the slots they occupy, by rank; every other item
    /// keeps its place.
    pub(crate) fn reorder<T>(
        &self,
        items: Vec<T>,
        rank_of: impl Fn(&T) -> Option<(u32, usize)>,
    ) -> Vec<T> {
        let slots = items
            .iter()
            .enumerate()
            .filter_map(|(slot, item)| rank_of(item).map(|rank| (slot, rank)))
            .collect::<Vec<_>>();
        let mut ordered = slots.clone();
        ordered.sort_by_key(|(_, rank)| *rank);
        let mut items = items.into_iter().map(Some).collect::<Vec<_>>();
        let moved = ordered
            .iter()
            .map(|(slot, _)| items[*slot].take().expect("each slot moves once"))
            .collect::<Vec<_>>();
        for ((slot, _), item) in slots.iter().zip(moved) {
            items[*slot] = Some(item);
        }
        items
            .into_iter()
            .map(|item| item.expect("every slot is refilled"))
            .collect()
    }

    /// Order a class's bridges like the forwarders they bridge.
    pub(crate) fn reorder_bridges(&self, ir: &mut IrFile) {
        if self.ranks.is_empty() {
            return;
        }
        for class in &mut ir.classes {
            let bridges = std::mem::take(&mut class.bridges);
            class.bridges = self.reorder(bridges, |bridge| {
                bridge
                    .target_function
                    .and_then(|function| self.rank(function))
            });
        }
    }
}
