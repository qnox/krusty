//! The frame kotlinc 2.5 opens for the adapter of a callable reference to an inline function:
//! `$i$f$<enclosing function>$<target>`, followed by the number the reference took when that name
//! was already taken. The adapter's inline body opens the target's own frame inside it.

use krusty::ir::{
    Callee, ExprId, FunId, IrCallableReference, IrDebugLocalProvenance, IrExpr, IrFile,
};

/// The inline function the adapter body calls: its declaration when it is a source function, and
/// the name it is called by. Looks through the lifted local functions an expansion calls.
fn inline_target(ir: &IrFile, body: ExprId) -> Option<(Option<FunId>, String)> {
    let mut pending = vec![body];
    while let Some(id) = pending.pop() {
        if let IrExpr::Call { callee, .. } = ir.expr(id) {
            match &**callee {
                Callee::Local { function, .. } if ir.inline_fns.contains(function) => {
                    return Some((Some(*function), String::new()));
                }
                Callee::Static { name, inline, .. } if inline.can_inline() => {
                    return Some((None, name.to_string()));
                }
                _ => {}
            }
        }
        krusty::ir::for_each_child(&ir.exprs, id, &mut |child| pending.push(child));
    }
    None
}

/// The full local name of the frame `reference` opens in `enclosing`, or `None` when `body`, the
/// reference's adapter body, calls no inline function or the selected kotlinc opens no such frame.
pub(crate) fn name(
    ir: &IrFile,
    enclosing: FunId,
    reference: &IrCallableReference,
    body: ExprId,
) -> Option<String> {
    if !ir
        .reference
        .has(krusty::kotlin_version::Quirk::InlineReferenceTargetOpensItsOwnFrame)
    {
        return None;
    }
    let (callee, target) = inline_target(ir, body)?;
    let mut name =
        crate::debug_local_names::inline_reference_frame_name(ir, enclosing, callee, &target);
    if let Some(number) = reference
        .lifting
        .as_deref()
        .and_then(|place| place.inlined_ordinal)
    {
        name = format!("{name}${number}");
    }
    Some(format!("$i$f${name}"))
}

/// The reference an inline call consumes whose adapter is `adapter`.
fn adapter_reference(ir: &IrFile, adapter: FunId) -> Option<&IrCallableReference> {
    ir.inline_callable_reference_arguments
        .iter()
        .find_map(|&argument| match ir.expr(argument) {
            IrExpr::CallableReference(reference) if reference.adapter == adapter => {
                Some(&**reference)
            }
            _ => None,
        })
}

/// The full local name of the frame ahead of the lambda marker of `adapter`, when common lowering
/// expanded that reference adapter in `enclosing`, as it does for the library scope functions.
pub(crate) fn expanded_name(ir: &IrFile, enclosing: FunId, adapter: FunId) -> Option<String> {
    let reference = adapter_reference(ir, adapter)?;
    name(
        ir,
        enclosing,
        reference,
        ir.functions[adapter as usize].body?,
    )
}

/// Whether the adapter of `reference` ends in a `return` whose line the inliner keeps: kotlinc
/// before 2.5 still returns from an adapted reference's adapter.
pub(crate) fn returns_from_adapter(ir: &IrFile, reference: &IrCallableReference) -> bool {
    !ir.reference
        .has(krusty::kotlin_version::Quirk::InlineReferenceTargetOpensItsOwnFrame)
        && reference.is_adapted()
}

/// Whether `stmts` open the expansion of a callable reference's adapter whose trailing value has no
/// `return` to mark.
pub(crate) fn expands_unreturning_adapter(ir: &IrFile, stmts: &[ExprId]) -> bool {
    stmts.iter().any(|&statement| {
        matches!(
            ir.debug_local_provenance(statement),
            Some(IrDebugLocalProvenance::LambdaFrameMarker { implementation, .. })
                if adapter_reference(ir, implementation)
                    .is_some_and(|reference| !returns_from_adapter(ir, reference))
        )
    })
}
