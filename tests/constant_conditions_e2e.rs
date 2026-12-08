//! kotlinc's `ConstantConditionEliminationMethodTransformer`: an `int` jump whose operands are
//! constants, directly or through locals, becomes a `goto` or goes, and the branch it no longer
//! takes goes with it.
//!
//! krusty kept `iload; ifeq` on an inline function's parameter bound to a constant argument, and a
//! comparison of two locals holding constants.
use super::common::{self, compare_with_kotlinc_plugin, method_instructions};
use super::temporary_elimination_e2e::stack_map;

const SOURCE: &str = "inline fun pick(b: Boolean): Int = if (b) 1 else 2\n\
    inline fun sign(x: Int): Int = if (x > 0) 1 else if (x < 0) -1 else 0\n\
    inline fun above(x: Int, limit: Int): Boolean = x > limit\n\
    fun constCond(): Int = pick(true)\n\
    fun constCondFalse(): Int = pick(false)\n\
    fun signOfMinus(): Int = sign(-200)\n\
    fun aboveZero(x: Int): Int = if (above(x, 0)) 1 else 2\n\
    fun localConsts(): Int {\n\
    \x20   val a = 3\n\
    \x20   val b = 40000\n\
    \x20   return if (a < b) a else b\n\
    }\n\
    fun localFlag(): Int {\n\
    \x20   val on = true\n\
    \x20   return if (on) 10 else 20\n\
    }\n\
    fun countToThree(): Int {\n\
    \x20   var i = 0\n\
    \x20   var s = 0\n\
    \x20   while (i < 3) {\n\
    \x20       s += i\n\
    \x20       i++\n\
    \x20   }\n\
    \x20   return s\n\
    }\n";

fn rows(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| row.to_string()).collect()
}

#[test]
fn a_jump_on_constants_folds_like_kotlincs() {
    let built = compare_with_kotlinc_plugin(
        "ConstantConditions",
        SOURCE,
        "ConstantConditionsKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are required");
    // Methods whose whole body, frames included, is kotlinc's. `countToThree` does not fold: its
    // loop head meets `i = 0` with `i + 1`, which is no constant.
    for member in ["int localConsts()", "int localFlag()", "int countToThree()"] {
        let reference = method_instructions(&built.reference, member);
        assert!(!reference.is_empty(), "{member} not found");
        assert_eq!(
            method_instructions(&built.krusty, member),
            reference,
            "{member}"
        );
        assert_eq!(
            stack_map(&built.krusty, member),
            stack_map(&built.reference, member),
            "{member} frames"
        );
    }
    assert_eq!(
        method_instructions(&built.reference, "int localConsts()"),
        rows(&[
            "0: iconst_3",
            "1: istore_0",
            "2: ldc # // int 40000",
            "4: istore_1",
            "5: iload_0",
            "6: ireturn",
        ])
    );
    // The inline calls fold the same way, after the `$i$f$` marker local (`iconst_0; istore`)
    // each expansion opens with.
    for (member, expected) in [
        (
            "int constCond()",
            &[
                "0: iconst_1",
                "1: istore_0",
                "2: iconst_0",
                "3: istore_1",
                "4: iconst_1",
                "5: ireturn",
            ][..],
        ),
        (
            "int constCondFalse()",
            &[
                "0: iconst_0",
                "1: istore_0",
                "2: iconst_0",
                "3: istore_1",
                "4: iconst_2",
                "5: ireturn",
            ][..],
        ),
        (
            "int signOfMinus()",
            &[
                "0: sipush -200",
                "3: istore_0",
                "4: iconst_0",
                "5: istore_1",
                "6: iconst_m1",
                "7: ireturn",
            ][..],
        ),
        // `x > limit` with `limit` bound to `0` compares `x` with zero (`ifle`), and the popped
        // `limit` load goes in a later pass.
        (
            "int aboveZero(int)",
            &[
                "0: iload_0",
                "1: istore_1",
                "2: iconst_0",
                "3: istore_2",
                "4: iconst_0",
                "5: istore_3",
                "6: iload_1",
                "7: ifle 14",
                "10: iconst_1",
                "11: goto 15",
                "14: iconst_0",
                "15: ifeq 22",
                "18: iconst_1",
                "19: goto 23",
                "22: iconst_2",
                "23: ireturn",
            ][..],
        ),
    ] {
        assert_eq!(
            method_instructions(&built.reference, member),
            rows(expected),
            "{member} (kotlinc)"
        );
        assert_eq!(
            method_instructions(&built.krusty, member),
            rows(expected),
            "{member}"
        );
    }
}

/// Folding changes nothing that runs: each sample returns what it returned before.
#[test]
fn folded_constant_conditions_still_run() {
    common::expect_box_ok_with_stdlib(
        &format!(
            "{SOURCE}\
             fun box(): String {{\n\
             \x20   if (constCond() != 1) return \"constCond\"\n\
             \x20   if (constCondFalse() != 2) return \"constCondFalse\"\n\
             \x20   if (signOfMinus() != -1) return \"signOfMinus\"\n\
             \x20   if (aboveZero(5) != 1) return \"aboveZero 5\"\n\
             \x20   if (aboveZero(0) != 2) return \"aboveZero 0\"\n\
             \x20   if (localConsts() != 3) return \"localConsts\"\n\
             \x20   if (localFlag() != 10) return \"localFlag\"\n\
             \x20   return if (countToThree() == 3) \"OK\" else \"countToThree\"\n\
             }}\n"
        ),
        "ConstantConditionsBox",
    );
}

/// Comparisons whose Boolean is materialized (`iconst_1; goto L; …; iconst_0; L: ifne`) and then
/// tested by an `||`/`&&` condition. From kotlinc 2.5 the elimination sends each `goto` that
/// carries a known `int` straight to the branch that value takes, past the second test; before
/// it the `goto` still jumps to the test.
const MATERIALIZED_CONDITIONS: &str = "fun primitives(flag: Byte, ratio: Float): String {\n\
    \x20   if (flag != 1.toByte() || ratio != 1.5f) return \"primitives\"\n\
    \x20   return \"OK\"\n\
    }\n\
    fun both(score: Double, other: Double): Boolean = score == 2.5 && other != 0.5\n\
    fun either(a: Float, b: Float): String =\n\
    \x20   if (a == 0f ||\n\
    \x20       b == 0f) \"zero\" else \"none\"\n\
    fun box(): String {\n\
    \x20   if (primitives(1, 1.5f) != \"OK\") return \"fail primitives\"\n\
    \x20   if (primitives(1, 2f) != \"primitives\") return \"fail ratio\"\n\
    \x20   if (!both(2.5, 1.0) || both(2.5, 0.5)) return \"fail both\"\n\
    \x20   if (either(1f, 0f) != \"zero\" || either(1f, 2f) != \"none\") return \"fail either\"\n\
    \x20   return \"OK\"\n\
    }\n";

#[test]
fn a_materialized_comparison_tested_again_matches_kotlinc() {
    let built = compare_with_kotlinc_plugin(
        "MaterializedConditions",
        MATERIALIZED_CONDITIONS,
        "MaterializedConditionsKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are required");
    // Each method's instructions, branch targets included.
    for member in [
        "java.lang.String primitives(byte, float)",
        "boolean both(double, double)",
        "java.lang.String either(float, float)",
        "java.lang.String box()",
    ] {
        let reference = method_instructions(&built.reference, member);
        assert!(!reference.is_empty(), "{member} not found");
        assert_eq!(
            method_instructions(&built.krusty, member),
            reference,
            "{member}"
        );
    }
}

/// A negated range membership: `!(x in a..b)` and `x !in array.indices` are kotlinc's `Not` over
/// the materialized conjunction, which `ifne` tests. From kotlinc 2.5 the elimination sends the
/// `goto` that carries each known `int` past that test; the jump over the threaded `goto` stays
/// because the label the threading made is a node of its own, not the label the method arrived
/// with. Before 2.5 the materialized Boolean is tested again.
const NEGATED_MEMBERSHIP: &str = include_str!("box_regressions/negatedRangeMembershipValue.kt");

#[test]
fn a_negated_range_membership_matches_kotlinc() {
    let built = compare_with_kotlinc_plugin(
        "NegatedMembership",
        NEGATED_MEMBERSHIP,
        "NegatedMembershipKt",
        &[common::stdlib_jar()],
        "17",
        &[],
    )
    .expect("reference kotlinc and javap are required");
    for member in [
        "boolean outside(int)",
        "boolean outsideIndices(int[], int)",
        "boolean notInside(int[], int)",
        "java.lang.String box()",
    ] {
        let reference = method_instructions(&built.reference, member);
        assert!(!reference.is_empty(), "{member} not found");
        assert_eq!(
            method_instructions(&built.krusty, member),
            reference,
            "{member}"
        );
    }
}
