//! JVM emission for reference-to-reference implicit coercions.

use krusty::ir::{IrConst, IrExpr};
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
use krusty::jvm::names::instanceof_internal_name;
use krusty::types::Ty;

/// Narrow one already-emitted reference operand when its physical target requires a JVM cast.
///
/// A direct null literal or null-typed operand (`aconst_null`, including after `Intrinsics.checkNotNull`)
/// has no runtime class to narrow: it satisfies every reference target, and kotlinc stores or
/// returns it without an otherwise-redundant `checkcast`. Operands typed as `java/lang/Void`
/// (`Nothing?`) and non-null operands keep the narrowing required by their distinct descriptors.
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
        || source == Ty::Null
        || matches!(operand, IrExpr::Const(IrConst::Null))
    {
        return false;
    }

    let internal = instanceof_internal_name(target);
    if internal == "java/lang/Object" {
        return false;
    }
    if internal == "kotlin/Unit" {
        // kotlinc coerces a generic call's erased `Unit` result as it does a `void` one: the value
        // is dropped and the singleton pushed where a value is consumed.
        code.pop();
        let unit = cw.fieldref("kotlin/Unit", "INSTANCE", "Lkotlin/Unit;");
        code.getstatic(unit, 1);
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

#[cfg(test)]
mod tests {
    use super::emit;
    use krusty::ir::{IrExpr, NullCheck};
    use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
    use krusty::types::Ty;

    #[test]
    fn null_source_skips_redundant_checkcast_while_void_source_keeps_it() {
        let null_assert = IrExpr::NotNullAssert {
            operand: 0,
            check: NullCheck::Source,
        };
        let mut cw = ClassWriter::new("Test", "java/lang/Object");

        let mut null_code = CodeBuilder::new(0);
        assert!(!emit(
            &null_assert,
            Ty::Null,
            Ty::String,
            None,
            &mut cw,
            &mut null_code
        ));
        assert!(null_code.bytes.is_empty());

        let mut void_code = CodeBuilder::new(0);
        emit(
            &null_assert,
            Ty::obj("java/lang/Void"),
            Ty::String,
            None,
            &mut cw,
            &mut void_code,
        );
        // checkcast (0xc0) + 2-byte constant-pool index
        assert_eq!(void_code.bytes.first().copied(), Some(0xc0));
        assert_eq!(void_code.bytes.len(), 3);
    }
}
