//! A declaration that takes the JVM signature of a hidden renamed Java method.
//!
//! A Java class can realize a builtin under another JVM name (`remove(int)` for `removeAt`,
//! `charAt` for `get`) and also declare the builtin's Kotlin name itself. Its renamed method then
//! stays only as a hidden declaration that still occupies the builtin's JVM signature, so a Kotlin
//! override of the Kotlin name collides with it. kotlinc reports the override at its name, as
//! ACCIDENTAL_OVERRIDE_CLASH_BY_JVM_SIGNATURE, before the backend compares any signature.

use super::inherited_signature_diagnostics::{render_signature, MemberView, SlotSignatureFacts};
use krusty::fir::{ResolvedFunctionOverrideTarget, ResolvedSlotFunction};
use krusty::ir::IrFile;

/// One clashing declaration: where kotlinc reports it and what it says.
pub(crate) struct RenamedBuiltinClash {
    pub(crate) offset: u32,
    pub(crate) message: String,
}

/// Every declaration of a class that overrides a hidden renamed Java method's Kotlin name with
/// that method's JVM descriptor, in source order.
pub(crate) fn clashes(ir: &IrFile, facts: &SlotSignatureFacts<'_>) -> Vec<RenamedBuiltinClash> {
    let mut reports = Vec::new();
    for class in &ir.classes {
        let Some(families) = ir.function_slot_families.get(&class.fq_name_id()) else {
            continue;
        };
        for family in families {
            for slot in family.slots.iter() {
                let Some(declared) = slot.first().filter(|first| first.declared_by_classifier)
                else {
                    continue;
                };
                let Some(offset) = name_offset(ir, declared) else {
                    continue;
                };
                let Some(descriptor) = declared_descriptor(ir, facts, declared) else {
                    continue;
                };
                // kotlinc reports a declaration once, for the first hidden method it clashes with.
                let hidden = slot
                    .iter()
                    .filter(|function| function.hidden_renamed)
                    .find_map(|function| {
                        let header = match function.target {
                            ResolvedFunctionOverrideTarget::External(target) => {
                                facts.callables.member_header(target)?
                            }
                            ResolvedFunctionOverrideTarget::Module(_) => return None,
                        };
                        (header.descriptor == descriptor).then_some((function, header))
                    });
                let Some((hidden, header)) = hidden else {
                    continue;
                };
                let owner = qualified_name(hidden.owner);
                let Some((_, natural)) = render_signature(&family.name, MemberView::Member(hidden))
                else {
                    continue;
                };
                let Some((_, renamed)) =
                    render_signature(header.physical_name(), MemberView::Member(hidden))
                else {
                    continue;
                };
                reports.push(RenamedBuiltinClash {
                    offset,
                    message: format!(
                        "This function accidentally overrides both '{natural}' defined in \
                         '{owner}' and a renamed function '{renamed}' defined in '{owner}' from \
                         JVM point of view because of mixed Java/Kotlin hierarchy.\n\
                         This situation provokes a JVM clash and is forbidden. To fix it, delete \
                         either this or one of the overridden functions."
                    ),
                });
            }
        }
    }
    reports.sort_by_key(|clash| clash.offset);
    reports
}

fn name_offset(ir: &IrFile, function: &ResolvedSlotFunction) -> Option<u32> {
    let ResolvedFunctionOverrideTarget::Module(callable) = function.target else {
        return None;
    };
    let function = *ir.checked_callable_functions.get(&callable)?;
    ir.function_position(function).name_offset
}

/// The descriptor the declared function's JVM method has.
fn declared_descriptor(
    ir: &IrFile,
    facts: &SlotSignatureFacts<'_>,
    function: &ResolvedSlotFunction,
) -> Option<String> {
    let ResolvedFunctionOverrideTarget::Module(callable) = function.target else {
        return None;
    };
    let realized = *ir.checked_callable_functions.get(&callable)?;
    Some(crate::ir_emit::function_descriptor(
        ir,
        facts.override_results,
        realized,
    ))
}

/// The declaring class as kotlinc names it: its fully qualified name.
fn qualified_name(owner: krusty::types::TypeName) -> String {
    owner.render().replace(['/', '$'], ".")
}
