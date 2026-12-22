//! Each backend's counted-loop policy over the same lowered IR. Header inlining is a target
//! policy: only a target that asks for it (the JVM) gets the nodes realizing the calls kotlinc
//! inlines into an unsigned loop's header, so the realizer leaves them out of every other target's
//! IR.

use krusty::backend::counted_loops::CountedLoopPolicy;
use krusty::fir::SyntheticOriginKind;
use krusty::ir::{IrExpr, IrFile, IrNodeOrigin, IrTypeOp};

/// A non-constant `UInt` range, a stepped one, and a `ULong` one bounded by an `until`.
const SOURCE: &str = "fun sink(x: UInt) {}\n\
    fun sinkLong(x: ULong) {}\n\
    fun closed(m: UInt, n: UInt) { for (i in m..n) { sink(i) } }\n\
    fun stepped(m: UInt, n: UInt) { for (i in m..n step 2) { sink(i) } }\n\
    fun longs(m: ULong, n: ULong) { for (i in m until n) { sinkLong(i) } }\n";

/// The checked IR of [`SOURCE`], realized under a target's `policy`.
fn realized(policy: CountedLoopPolicy) -> IrFile {
    realized_source(SOURCE, "UnsignedLoops", policy)
}

/// The checked IR of `source`, realized under a target's `policy`.
fn realized_source(source: &str, stem: &str, policy: CountedLoopPolicy) -> IrFile {
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
            krusty::jvm::classpath::Classpath::new(krusty::toolchain::jvm_classpath_jars_for(
                "// WITH_STDLIB",
            )),
        ))
        .expect("JVM provider initialization"),
    );
    krusty::fir_lower::single_source_lowering::lower_and_realize_counted_loops(
        source, stem, platform, policy,
    )
}

/// How many nodes are representation coercions, and how many realize a call kotlinc inlines.
fn counts(ir: &IrFile) -> (usize, usize) {
    let coercions = ir
        .exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::TypeOp {
                    op: IrTypeOp::ImplicitCoercion,
                    ..
                }
            )
        })
        .count();
    let inlined = ir
        .fir_origins
        .values()
        .filter(|origin| {
            matches!(
                origin,
                IrNodeOrigin::Synthetic {
                    kind: SyntheticOriginKind::InlinedCall,
                    ..
                }
            )
        })
        .count();
    (coercions, inlined)
}

#[test]
fn only_the_jvm_policy_realizes_the_header_s_inlined_calls() {
    let pre_tested = realized(krusty::js::backend::COUNTED_LOOPS);
    let jvm = realized(crate::COUNTED_LOOPS);
    // Same-type `UInt`/`ULong` bounds need no redundant coercion. Only the JVM adds the 7
    // `toInt()`/`toLong()` representation coercions of non-constant unsigned bounds, and marks
    // those and the 3 unsigned `compareTo` calls as inlined.
    assert_eq!(counts(&pre_tested), (0, 0));
    assert_eq!(counts(&jvm), (7, 10));
    for (&expression, origin) in &jvm.fir_origins {
        if matches!(
            origin,
            IrNodeOrigin::Synthetic {
                kind: SyntheticOriginKind::InlinedCall,
                ..
            }
        ) {
            assert!(
                jvm.start_line(expression).is_some(),
                "generated inlined call {expression} is missing its start_line"
            );
            assert_eq!(jvm.start_line(expression), jvm.source_line(expression));
        }
    }
}

/// How many progression values the realized function bodies store: a loop that builds its
/// progression keeps it in one temporary, and a counted one has none.
fn stored_progressions(ir: &IrFile) -> usize {
    let progression = krusty::types::Ty::obj("kotlin/ranges/IntProgression");
    let mut stored = 0;
    let mut pending: Vec<_> = ir
        .functions
        .iter()
        .filter_map(|function| function.body)
        .collect();
    while let Some(expression) = pending.pop() {
        if matches!(
            &ir.exprs[expression as usize],
            IrExpr::Variable { ty, .. } if *ty == progression
        ) {
            stored += 1;
        }
        krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
    }
    stored
}

#[test]
fn only_a_policy_that_counts_until_steps_skips_building_the_progression() {
    // kotlinc builds `0 until 16 step 2` as a progression and reads its bounds, and the JVM must
    // match that. Native counts the same loop from `0..15` instead, so no progression is stored.
    let source = "fun sink(x: Int) {}\n\
        fun stepped() { for (i in 0 until 16 step 2) { sink(i) } }\n";
    let jvm = realized_source(source, "UntilSteps", crate::COUNTED_LOOPS);
    let counted = CountedLoopPolicy {
        until_steps: krusty::backend::counted_loops::UntilSteps::Counted,
        ..crate::COUNTED_LOOPS
    };
    let native = realized_source(source, "UntilSteps", counted);
    assert_eq!(stored_progressions(&jvm), 1);
    assert_eq!(stored_progressions(&native), 0);
}

#[test]
fn nullable_loop_variable_declares_separate_slot_and_coerces_overflow_check() {
    let source = "fun sink(x: Int?) {}\n\
        fun run(r: IntRange) { for (i: Int? in r) { sink(i) } }\n";
    let ir = realized_source(source, "NullableLoopVar", crate::COUNTED_LOOPS);
    let run = ir
        .functions
        .iter()
        .find(|function| function.name == "run")
        .and_then(|function| function.body)
        .expect("run body");
    let nullable_int = krusty::types::Ty::nullable(krusty::types::Ty::Int);
    let mut nullable_vars = Vec::new();
    let mut counter_coercions = 0usize;
    let mut stack = vec![run];
    while let Some(id) = stack.pop() {
        match ir.expr(id) {
            IrExpr::Variable { index, ty, .. } if *ty == nullable_int => {
                nullable_vars.push(*index);
            }
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                type_operand,
                ..
            } if *type_operand == krusty::types::Ty::Int => {
                counter_coercions += 1;
            }
            _ => {}
        }
        krusty::ir::for_each_child(&ir.exprs, id, &mut |child| stack.push(child));
    }
    assert_eq!(nullable_vars.len(), 1);
    assert_eq!(counter_coercions, 1);
}
