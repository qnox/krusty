//! Bytecode and runtime parity against kotlinc for `$default` call receiver coercion
//! (`checkcast` to the declaring supertype, skipped when boxing a value class directly
//! into a non-generic interface).

use super::common;

const SOURCE: &str = include_str!("box_regressions/defaultCallReceiverCast.kt");

#[test]
fn default_call_receiver_cast_matches_kotlinc_bytes() {
    let classes = common::classes_against_kotlinc_module(&[("DefaultCallReceiverCast.kt", SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn default_call_receiver_cast_runs() {
    common::expect_box_ok_files_with_stdlib(
        &[("DefaultCallReceiverCast.kt", SOURCE)],
        "DefaultCallReceiverCast",
    );
}

#[test]
fn value_class_default_call_receiver_cast_matches_kotlinc_bytes() {
    const SRC: &str = r#"
interface NonGen {
    fun f(x: Int = 1) = x
}
interface NonGenSub : NonGen
interface Gen<T> {
    fun fg(x: Int = 2) = x
}

@JvmInline
value class VNSub(val x: Int) : NonGenSub

@JvmInline
value class VGen(val x: Int) : Gen<Int>

fun box(): String {
    val vn: VNSub? = VNSub(1)
    val sum = VNSub(1).f() + VGen(1).fg() + vn!!.f()
    return if (sum == 4) "OK" else "fail: $sum"
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("ValueDefaultReceiverCast.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_same_as_kotlinc(SRC, "ValueDefaultReceiverCastBox");
}
