//! kotlinc's JVM line-number rule, by IR node kind.
//!
//! kotlinc's `ExpressionCodegen` decides every `LineNumberTable` entry from the kind of the IR
//! element it visits and that element's offsets; lowering gave every element the offsets of the
//! FIR element that built it. This module is that decision for krusty's IR: which nodes mark
//! their own line where their code starts, before their operands, and which mark it only at the
//! instruction that completes them (or not at all). Emission asks here instead of marking per
//! construct.
//!
//! The kotlinc sites (2.4.21, `compiler/ir/backend.jvm/codegen/.../ExpressionCodegen.kt`):
//!
//! - before operands: `visitGetValue`, `visitConst`, `visitFieldAccess`, `visitWhen`, `visitThrow`,
//!   `visitTry`, `visitBreakContinue`, `visitConstructorCall`, an intrinsic call and a suspend
//!   call;
//! - after operands: an ordinary call before its `invoke`, `visitReturn`, `visitVariable` and
//!   `visitSetValue` before their store;
//! - never at their start: blocks, type operators and loops, whose first line is the first line an
//!   inner node marks.
//!
//! A string concatenation is realized as kotlinc's `JvmStringConcatenationLowering` builds it: a
//! `StringBuilder` constructor call at the concatenation's offsets, which marks its start.
//!
//! Whether a mark writes an entry is decided by the method's line mapper
//! ([`krusty::jvm::classfile::CodeBuilder::line_mapper`]), kotlinc's `LineNumberMapper`: a mark of
//! the line it marked last writes nothing, an inlined call makes it forget that line (or, inside a
//! condition, registers it again at once), and every other mark appends an entry, a second one at
//! the same offset included.

mod intrinsic_calls;
mod sites;

pub(crate) use sites::{
    visit_break_continue, visit_const, visit_discarded_const, visit_folded_answer, visit_try,
    visit_when, NodeLines, SiteMark,
};

pub(crate) use intrinsic_calls::{
    inversion_mask_line, is_elvis_operand, states_line_before_operands,
};

use crate::default_call_operands::DefaultCallOperands;
use krusty::fir::SyntheticOriginKind;
use krusty::ir::{ExprId, IrExpr, IrFile, IrNodeOrigin, IrTypeOp, NullCheck};

/// Whether kotlinc marks `expression`'s line where its code starts, before its operands.
///
/// A node that marks only after its operands (a call at its `invoke`, a `return`, a store) or not
/// at all (a block, a cast, a concatenation, a loop) leaves its first line to the first operand
/// that marks one, as kotlinc's visitor does.
pub(crate) fn marks_line_at_start(ir: &IrFile, expression: ExprId) -> bool {
    // An inline call marks its line before the inliner copies the callee's body (kotlinc's
    // `visitCall` mark ahead of `IrInlineCodegen.genCall`), after the operands are generated. A
    // block that binds those operands first does not mark where the block starts: that instruction
    // is an operand, and a positionless context load must not take the call's line. The operand
    // or the copied body marks the line.
    if realizes_inlined_call(ir, expression) && inlined_call_marks_where_it_starts(ir, expression) {
        return true;
    }
    // `suspendCoroutineUninterceptedOrReturn` realized in place is a suspend call, which kotlinc
    // marks where it starts, ahead of the operand it passes the block.
    if ir.is_unintercepted_suspension(expression) {
        return true;
    }
    match ir.expr(expression) {
        // `E.values()` and `E.entries` are calls without operands: their invoke is where they
        // start, so they mark there like any node that marks before its operands.
        IrExpr::Call { .. }
        | IrExpr::MethodCall { .. }
        | IrExpr::InvokeFunction { .. }
        | IrExpr::EnumValueOf { .. } => ir.suspend_calls.contains_key(&expression),
        // A block that opens an inline frame is an inlined call realized in place, a lambda's
        // invocation included: the call marks its line ahead of the body its frame marker opens.
        // An unsigned bitwise operation is a call of the standard library's `@InlineOnly` member
        // over the signed carrier, which marks once its arguments are generated; a signed one is
        // an intrinsic, which marks before them.
        IrExpr::PrimitiveBinOp { .. } => !has_unsigned_result(ir, expression),
        // A block of no statements realizing an invocation in place around such a block marks
        // the invocation's line there.
        IrExpr::Block { stmts, value } => {
            (is_direct_invoke_block(ir, expression) && ir.is_unit_only_scaffolding(expression))
                || match stmts.first() {
                    Some(&first) => matches!(ir.expr(first), IrExpr::InlineFrameMarker),
                    None => value.is_some_and(|value| opens_inline_frame(ir, value)),
                }
        }
        // A property read or write is realized as a call of its accessor, which marks at its
        // invoke; one realized as a field access marks where its realization is chosen, as
        // kotlinc's `visitFieldAccess` does before the receiver.
        // A source `!!` marks before its operand through [`states_line_at_start`]. An implicit
        // not-null cast marks once the value is on the stack, at `checkNotNullExpressionValue`,
        // not on the first instruction of that value.
        IrExpr::NotNullAssert { .. }
        | IrExpr::PropertyRead { .. }
        | IrExpr::PropertyWrite { .. }
        | IrExpr::Return(_)
        | IrExpr::Variable { .. }
        | IrExpr::SetValue { .. }
        | IrExpr::TypeOp { .. }
        | IrExpr::ReifiedTypeOp { .. }
        | IrExpr::While { .. }
        | IrExpr::BottomValue { .. }
        | IrExpr::InlineFrameMarker
        // `visitClassReference` marks no line: an unbound class literal and a reified
        // `T::class` leave their line to the next operand or consumer that marks one; `T::class.java`
        // (`kclass: false`) is `JavaClassProperty` and marks where it starts.
        | IrExpr::KClassLiteral { value: None, .. }
        | IrExpr::ReifiedClassMarker { kclass: true, .. }
        // An `invokedynamic` concatenation has no constructor to mark. The `StringBuilder` form
        // marks its own `new`; the first operand marks an indy concatenation.
        | IrExpr::StringConcat(..) => false,
        // An empty vararg marks nothing, and the call it is passed to marks its line at the
        // invoke: kotlinc builds an omitted vararg's array, and an empty factory's (`arrayOf()`),
        // without offsets. `emptyArray()` is a call of its own and marks its line.
        IrExpr::Vararg { elements, .. } => {
            !elements.is_empty()
                || (ir.source_line(expression).is_some() && ir.factory_line(expression).is_none())
        }
        // A branchless non-exhaustive `when {}` emits no instructions (kotlinc's fir2ir emits no
        // `IrWhen` for it), so it carries no start line either.
        IrExpr::When { branches, .. }
            if branches.is_empty() && !ir.whens.exhaustive.contains_key(&expression) =>
        {
            false
        }
        _ => true,
    }
}

/// Whether `expression` is the array of an empty array factory call (`arrayOf()`,
/// `intArrayOf()`). kotlinc builds that array without offsets, so nothing marks it: a declaration
/// storing it takes only its own line, at the store. `emptyArray()` is a call of its own and has
/// offsets.
pub(crate) fn is_offsetless_empty_factory_array(ir: &IrFile, expression: ExprId) -> bool {
    matches!(ir.expr(expression), IrExpr::Vararg { elements, .. } if elements.is_empty())
        && ir.factory_line(expression).is_some()
}

/// Whether `expression` states its own line where its code starts even where it is a statement or
/// an operand whose own kind marks nothing there:
///
/// - a source `!!`, kotlinc's `CHECK_NOT_NULL` intrinsic call, which marks before its operand; an
///   implicit coercion of its result is a type operator, which marks nothing of its own;
/// - an elvis, which kotlinc's `visitBlock` of the `ELVIS` block marks where it starts (the
///   `when` it folds to marks the same line again, which writes nothing). A later link of an elvis
///   chain is folded into the chain's block and opens none.
pub(crate) fn states_line_at_start(ir: &IrFile, expression: ExprId) -> bool {
    match ir.expr(expression) {
        IrExpr::NotNullAssert {
            check: NullCheck::Source,
            ..
        } => true,
        IrExpr::TypeOp {
            op: IrTypeOp::ImplicitCoercion,
            arg,
            ..
        } => states_line_at_start(ir, *arg),
        IrExpr::Block {
            value: Some(value), ..
        } => ir.whens.elvises.contains_key(value) && !ir.whens.elvis_chain_links.contains(value),
        _ => false,
    }
}

/// Whether `expression` marks its own line before its operands wherever it is emitted, a statement
/// included: an intrinsic or safe call ([`states_line_before_operands`]) or a node whose kind
/// kotlinc marks so ([`states_line_at_start`]).
pub(crate) fn marks_line_before_operands(
    ir: &IrFile,
    realized: &DefaultCallOperands,
    expression: ExprId,
) -> bool {
    states_line_before_operands(ir, realized, expression) || states_line_at_start(ir, expression)
}

/// Whether a value `expression` marks its line where its code starts: its kind marks there
/// ([`marks_line_at_start`]), or it marks before its operands wherever it is emitted.
pub(crate) fn marks_value_line_at_start(
    ir: &IrFile,
    realized: &DefaultCallOperands,
    expression: ExprId,
) -> bool {
    marks_line_at_start(ir, expression) || marks_line_before_operands(ir, realized, expression)
}

/// Whether `expression`'s line is one the inliner copies with an inline function's compiled body
/// rather than a position of the caller's source: a line of an external inline declaration's own
/// body, or the synthetic line an `@InlineOnly` lambda marker takes. kotlinc's inliner copies such
/// a `LineNumberNode` in front of the instruction it numbers, so it marks where the node starts.
pub(crate) fn is_copied_inline_line(ir: &IrFile, expression: ExprId) -> bool {
    ir.external_frame_lines.contains_key(&expression)
        || ir.inline_synthetic_lines.contains(&expression)
}

/// Whether an inlined call's line is the first instruction of `expression`.
///
/// A block that opens on its frame marker has no operand prefix, so the mark is where the block
/// starts. A block that stores operands first leaves the line to those operands and to the copied
/// body: the frame marker carries the callee's line, and a positionless operand load must not
/// take the caller's.
pub(crate) fn inlined_call_marks_where_it_starts(ir: &IrFile, expression: ExprId) -> bool {
    match ir.expr(expression) {
        IrExpr::Block { stmts, value } => match stmts.first() {
            Some(&first) => matches!(ir.expr(first), IrExpr::InlineFrameMarker),
            None => value.is_some_and(|value| opens_inline_frame(ir, value)),
        },
        _ => true,
    }
}

/// Whether `expression` realizes an inlined call whose body runs in place around operands
/// evaluated ahead of it rather than as an inline block (`UInt.rangeTo`, `UInt.compareTo`,
/// `UInt.toInt`/`ULong.toLong`, `Char.code`).
///
/// kotlinc generates such a call's operands before it marks its line, so the call's mark follows
/// the operands' own via [`CodeBuilder::mark_in_place_call_line`] and is skipped at the node's
/// start and at any invoke inside its expanded body.
pub(crate) fn is_in_place_expansion(ir: &IrFile, expression: ExprId) -> bool {
    realizes_inlined_call(ir, expression) && !matches!(ir.expr(expression), IrExpr::Block { .. })
}

/// Whether `expression` realizes an inlined call in place (`SyntheticOriginKind::InlinedCall`) or
/// is an external-inline expansion lowered from its declaration plan.
///
/// Calls left as bytecode-inlined `Callee::Static` handles are spliced directly during emission
/// rather than expanded in place in IR, so they mark their own call site and inline frames there.
pub(crate) fn realizes_inlined_call(ir: &IrFile, expression: ExprId) -> bool {
    if matches!(ir.expr(expression), IrExpr::Const(_))
        && ir
            .reference
            .has(krusty::kotlin_version::Quirk::FoldedInlineCallDropsLineBoundary)
    {
        return false;
    }
    if is_bytecode_inlined_call(ir, expression) {
        return false;
    }
    ir.external_inline_expansions.contains(&expression)
        || matches!(
            ir.fir_origins.get(&expression),
            Some(IrNodeOrigin::Synthetic {
                kind: SyntheticOriginKind::InlinedCall,
                ..
            })
        )
}

pub(crate) fn is_bytecode_inlined_call(ir: &IrFile, expression: ExprId) -> bool {
    matches!(
        ir.expr(expression),
        IrExpr::Call { callee, .. }
            if matches!(
                callee.as_ref(),
                krusty::ir::Callee::Static { inline, .. } if inline.can_inline()
            )
    )
}

/// Whether `expression` is a block whose first statement opens an inline frame.
fn opens_inline_frame(ir: &IrFile, expression: ExprId) -> bool {
    matches!(ir.expr(expression), IrExpr::Block { stmts, .. }
        if stmts.first().is_some_and(|&first| matches!(ir.expr(first), IrExpr::InlineFrameMarker)))
}

/// Whether `expression`'s checked result is an unsigned integer.
fn has_unsigned_result(ir: &IrFile, expression: ExprId) -> bool {
    ir.logical_type(expression)
        .is_some_and(|ty| ty.canonical_semantic().non_null().is_unsigned())
}

/// Whether `expression` was built by splicing an immediately invoked lambda or reference.
pub(crate) fn is_direct_invoke_block(ir: &IrFile, expression: ExprId) -> bool {
    matches!(
        ir.fir_origins.get(&expression),
        Some(IrNodeOrigin::Synthetic {
            kind: SyntheticOriginKind::DirectInvokeBlock,
            ..
        })
    )
}

#[cfg(test)]
mod tests {
    use super::{is_in_place_expansion, marks_line_at_start, realizes_inlined_call};
    use krusty::fir::{OriginId, SyntheticOriginKind};
    use krusty::ir::{Callee, IrExpr, IrFile, IrIntrinsic, IrNodeOrigin, IrTypeOp};
    use krusty::libraries::InlineKind;
    use krusty::types::{type_name, Ty};

    #[test]
    fn non_block_inlined_calls_are_in_place_expansions() {
        let mut ir = IrFile::default();
        let arg = ir.add_expr(IrExpr::GetValue(0));
        let inlined_origin = || IrNodeOrigin::Synthetic {
            cause: OriginId::from_raw(0),
            kind: SyntheticOriginKind::InlinedCall,
        };
        let inlined_coercion =
            ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, arg, Ty::ULong));
        ir.fir_origins.insert(inlined_coercion, inlined_origin());
        let plain_coercion =
            ir.add_expr(IrExpr::type_op(IrTypeOp::ImplicitCoercion, arg, Ty::ULong));

        let make_call = |ir: &mut IrFile| {
            ir.add_expr(IrExpr::Call {
                callee: Box::new(Callee::Intrinsic {
                    operation: IrIntrinsic::UnsignedCompare { operand: Ty::UInt },
                    ret: Ty::Int,
                }),
                dispatch_receiver: None,
                args: vec![arg, arg],
            })
        };
        let inlined_call = make_call(&mut ir);
        ir.fir_origins.insert(inlined_call, inlined_origin());
        let plain_call = make_call(&mut ir);

        let bytecode_inlined_call = ir.add_expr(IrExpr::Call {
            callee: Box::new(Callee::Static {
                owner: type_name("kotlin/ranges/URangesKt"),
                name: "rangeUntil".to_string(),
                descriptor: "(II)Lkotlin/ranges/UIntRange;".to_string(),
                inline: InlineKind::MustInline,
            }),
            dispatch_receiver: None,
            args: vec![arg, arg],
        });
        ir.fir_origins
            .insert(bytecode_inlined_call, inlined_origin());

        let inlined_block = ir.add_expr(IrExpr::Block {
            stmts: Vec::new(),
            value: Some(arg),
        });
        ir.fir_origins.insert(inlined_block, inlined_origin());
        ir.external_inline_expansions.insert(inlined_block);

        assert!(is_in_place_expansion(&ir, inlined_coercion));
        assert!(is_in_place_expansion(&ir, inlined_call));
        assert!(!realizes_inlined_call(&ir, bytecode_inlined_call));
        assert!(!is_in_place_expansion(&ir, bytecode_inlined_call));
        assert!(!is_in_place_expansion(&ir, plain_coercion));
        assert!(!is_in_place_expansion(&ir, plain_call));
        assert!(!is_in_place_expansion(&ir, inlined_block));
    }

    #[test]
    fn reified_kclass_marker_leaves_line_to_consumer_unlike_java_class_token() {
        let mut ir = IrFile::default();
        let unbound_kclass = ir.add_expr(IrExpr::KClassLiteral {
            classifier: None,
            value: None,
            type_argument: false,
        });
        let reified_kclass = ir.add_expr(IrExpr::ReifiedClassMarker {
            name: "T".to_string(),
            erased: type_name("java/lang/Object"),
            kclass: true,
        });
        let reified_java_class = ir.add_expr(IrExpr::ReifiedClassMarker {
            name: "T".to_string(),
            erased: type_name("java/lang/Object"),
            kclass: false,
        });

        assert!(!marks_line_at_start(&ir, unbound_kclass));
        assert!(!marks_line_at_start(&ir, reified_kclass));
        assert!(marks_line_at_start(&ir, reified_java_class));
    }
}
