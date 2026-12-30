//! The final bridges a source superclass publishes for the collection members it takes from the
//! builtins, which a subclass inherits and must not declare again.
//!
//! kotlinc's `BridgeLowering` blacklists the special bridge of every declaration a member
//! overrides in a Kotlin superclass, fake overrides included, so this follows from the
//! superclass's own view of the collection, whichever file declares it.

use krusty::ir::{IrAppliedClassifier, IrFile};
use krusty::jvm::classpath::Classpath;

use super::{
    bridge_members_of, builtin_faces_of, descriptor, jdk_members_are_java, physical_result,
    SlotMapping,
};

/// The `(name, descriptor)` of each final special bridge a source superclass with the checked
/// `hierarchy` publishes:
/// a renamed member's physical name at the superclass's own types, and a type-checked member's
/// erased entry where the superclass specializes a parameter away from `Object`.
pub(crate) fn source_superclass_finals(
    ir: &IrFile,
    classpath: &Classpath,
    hierarchy: &[IrAppliedClassifier],
) -> Vec<(String, String)> {
    let mut finals = Vec::new();
    for member in bridge_members_of(
        classpath,
        builtin_faces_of(classpath, hierarchy),
        SlotMapping::Kotlin,
        jdk_members_are_java(ir),
    ) {
        let member = member.boxed_int_carried_parameter(ir);
        let result = physical_result(ir, &member, member.generic_result);
        let specialized = descriptor(&member.parameters, result);
        if member.kotlin_jvm_name() != member.physical_name {
            finals.push((member.physical_name.clone(), specialized));
        } else if member.policy.is_some()
            && parameters_of(&specialized) != parameters_of(&member.descriptor)
        {
            // Only a specialized parameter leaves an erased entry to guard: a narrower result
            // alone writes no checked bridge.
            finals.push((member.physical_name.clone(), member.descriptor.clone()));
            // A superclass that also narrows the result publishes the entry at that result.
            let narrowed = format!(
                "{}){}",
                parameters_of(&member.descriptor),
                specialized.split_once(')').map_or("", |(_, result)| result)
            );
            if narrowed != member.descriptor {
                finals.push((member.physical_name.clone(), narrowed));
            }
        }
    }
    finals
}

fn parameters_of(descriptor: &str) -> &str {
    descriptor
        .split_once(')')
        .map_or(descriptor, |(parameters, _)| parameters)
}
