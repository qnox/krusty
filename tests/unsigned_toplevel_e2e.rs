//! Top-level properties initialized from unsigned literals (`val ua = 1234U`) infer `UInt`/`ULong`.
//! Round-tripped under `-Xverify:all`.

use super::common;

fn run(src: &str) -> Option<String> {
    common::compile_and_run_with_stdlib(src, "P")
}

#[test]
fn toplevel_unsigned_literal_property() {
    // Corpus unsignedTypes/... shape.
    const SRC: &str = "val ua = 1234U\n\
val ub = 1U\n\
fun box(): String {\n\
    if (ua + ub != 1235U) return \"fail add\"\n\
    if (ua == ub) return \"fail eq\"\n\
    return \"OK\"\n\
}\n";
    let out = run(SRC).expect("top-level unsigned literal property should compile + run");
    assert_eq!(out, "OK");
}

#[test]
fn unsigned_string_concat_and_ulong_promotion() {
    // `"x" + uint` must print the UNSIGNED value; a `U` literal exceeding UInt.MAX is a ULong.
    const SRC: &str = "fun box(): String {\n\
    val s = \"INT \" + 0x8fffffffU\n\
    if (s != \"INT 2415919103\") return \"fail int: \" + s\n\
    val l = \"LONG \" + 0xffff_ffff_ffffU\n\
    if (l != \"LONG 281474976710655\") return \"fail long: \" + l\n\
    return \"OK\"\n\
}\n";
    let out = run(SRC).expect("unsigned string concat should compile + run");
    assert_eq!(out, "OK");
}

#[test]
fn unsigned_tostring_uses_unsigned_semantics() {
    // Corpus unsignedTypes/unsignedIntToString.kt + unsignedLongToString.kt: `.toString()` on an
    // unsigned literal must render the UNSIGNED value, not the signed carrier.
    const SRC: &str = "fun box(): String {\n\
    val min = 0U.toString()\n\
    if (\"0\" != min) return \"fail min: \" + min\n\
    val middle = 2_147_483_647U.toString()\n\
    if (\"2147483647\" != middle) return \"fail mid: \" + middle\n\
    val max = 4_294_967_295U.toString()\n\
    if (\"4294967295\" != max) return \"fail max: \" + max\n\
    val lmax = 18_446_744_073_709_551_615UL.toString()\n\
    if (\"18446744073709551615\" != lmax) return \"fail lmax: \" + lmax\n\
    return \"OK\"\n\
}\n";
    let out = run(SRC).expect("unsigned toString should compile + run");
    assert_eq!(out, "OK");
}

#[test]
fn facade_unsigned_setter_mangling_matches_kotlinc() {
    const SRC: &str = include_str!("box_regressions/facadeValueClassSetterMangling.kt");
    let out = run(SRC).expect("facade unsigned setters should compile + run");
    assert_eq!(out, "OK");
    common::byte_diff_against_kotlinc_cp(
        "FacadeUnsignedSetters",
        SRC,
        "FacadeUnsignedSettersKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("facade differs from kotlinc: {diff}"));
}

#[test]
fn facade_jvm_name_setter_and_cross_file_unsigned_writes_match_kotlinc() {
    const SRC: &str = "\
@set:JvmName(\"customSet\")\n\
var gj: UInt = 1u\n\
@JvmInline\n\
value class BoxedId(val raw: Int)\n\
var boxed: BoxedId = BoxedId(7)\n\
fun box(): String {\n\
    gj = 42u\n\
    boxed = BoxedId(99)\n\
    return if (gj == 42u && boxed.raw == 99) \"OK\" else \"fail\"\n\
}\n";
    assert_eq!(run(SRC).as_deref(), Some("OK"));
    common::byte_diff_against_kotlinc_cp(
        "FacadeJvmNameAndValueSetter",
        SRC,
        "FacadeJvmNameAndValueSetterKt",
        &[common::stdlib_jar()],
    )
    .expect("reference kotlinc is provisioned")
    .unwrap_or_else(|diff| panic!("@set:JvmName/value-class facade differs from kotlinc: {diff}"));

    const LIB: &str = "\
package lib\n\
var gi: UInt = 0u\n\
var gbn: UByte? = null\n\
var gk: UInt = 1u\n\
    get() = field\n\
";
    const CALLER: &str = "\
import lib.*\n\
fun updateAndRead(v: UByte?): String {\n\
    gi = 12u\n\
    gbn = v\n\
    gk = 99u\n\
    return if (gi == 12u && gk == 99u) \"OK\" else \"fail\"\n\
}\n";
    for diff in common::class_bytes_diffs_against_kotlinc(
        "CrossFileUnsignedSetterCaller",
        &[("Lib.kt", LIB)],
        CALLER,
        "CrossFileUnsignedSetterCallerKt",
        &["updateAndRead"],
    )
    .expect("reference kotlinc is provisioned")
    {
        diff.unwrap_or_else(|d| panic!("cross-file unsigned setter caller differs: {d}"));
    }
}
