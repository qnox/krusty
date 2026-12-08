//! The members a class inherits from a superclass the target lays out itself, as implementations
//! of interface members.
//!
//! A target that owns the superclass's layout has no table of it to inherit a slot from, so the
//! class forwards the inherited member to the superclass's own body (which the target emits as a
//! function of its receiver) exactly as an interface delegation forwards to its delegate. A target
//! that inherits the member itself (JVM) leaves the class untouched.

use crate::fir::{DeclarationKind, ResolvedModuleIndex};
use crate::ir::{IrExpr, IrFile};

use super::interface_delegation::{add_function_forwarder, delegated_call};
use super::FirFileLoweringFailure;

pub(super) fn finalize_inherited_superclass_members(
    index: &ResolvedModuleIndex,
    ir: &mut IrFile,
) -> Result<(), FirFileLoweringFailure> {
    let mut classifiers = ir
        .checked_classifier_classes
        .keys()
        .copied()
        .collect::<Vec<_>>();
    classifiers.sort_by_key(|declaration| declaration.raw());
    for declaration in classifiers {
        if index
            .declaration_anchor(declaration)
            .is_none_or(|anchor| anchor.kind != DeclarationKind::Classifier)
            || index.declaration_header(declaration).is_none()
        {
            continue;
        }
        let Some(class) = ir.checked_classifier_classes.get(&declaration).copied() else {
            continue;
        };
        for member in index.inherited_superclass_members(declaration) {
            if !ir.target_represents(member.superclass) {
                continue;
            }
            let owner = ir.classes[class as usize].fq_name;
            let declared = ir.function_overrides.get(&owner).is_some_and(|edges| {
                edges.iter().any(|edge| {
                    member
                        .forwarder
                        .overridden
                        .iter()
                        .any(|overridden| overridden.target == edge.overridden)
                })
            });
            if declared {
                continue;
            }
            let receiver = ir.add_expr(IrExpr::GetValue(0));
            let result = delegated_call(index, ir, &member.forwarder.call, receiver)?;
            add_function_forwarder(
                index,
                ir,
                class,
                declaration,
                &member.forwarder,
                result,
                None,
            )?;
        }
    }
    Ok(())
}
