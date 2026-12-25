//! JVM emission for reference-to-reference implicit coercions.

use krusty::ir::{IrConst, IrExpr};
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
use krusty::jvm::names::instanceof_internal_name;
use krusty::types::Ty;

/// Narrow one already-emitted reference operand when its physical target requires a JVM cast.
///
/// A direct null literal has no runtime class to narrow: `aconst_null` satisfies every reference
/// target, and kotlinc stores it without an otherwise-redundant `checkcast`. Non-null operands keep
/// the narrowing required by their distinct physical descriptors.
///
/// `restored_line` is the call's line when the operand is an inlined call realized in place. The
/// inliner ends such a body with an entry for the call's line, so a cast that follows it belongs to
/// that line; the entry is written once the cast is certain to be emitted. Returns whether it
/// was: without a cast the inlined body's own closing entry stays the call's line.
pub(super) fn emit(
    operand: &IrExpr,
    source: Ty,
    target: Ty,
    restored_line: Option<u32>,
    cw: &mut ClassWriter,
    code: &mut CodeBuilder,
) -> bool {
    if !source.is_reference()
        || !target.is_reference()
        || krusty::jvm::names::same_type_descriptor(source, target)
        || matches!(operand, IrExpr::Const(IrConst::Null))
    {
        return false;
    }

    let internal = instanceof_internal_name(target);
    if internal == "java/lang/Object" {
        return false;
    }
    if let Some(line) = restored_line {
        // kotlinc forgets its last line after an inlined body, so the cast writes the call's line
        // even when the body's last entry was already that line.
        code.forget_line();
        code.mark_line(line);
    }
    code.checkcast(cw.class_ref(&internal));
    restored_line.is_some()
}
