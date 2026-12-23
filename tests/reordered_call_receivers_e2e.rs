//! Differential bytecode-identity checks for dispatch receivers, extension receivers, and
//! widened value-class/scalar operands on calls whose named arguments reorder evaluation order.

use super::common;

fn assert_byte_identical_and_ok_with_deps(
    stem: &str,
    lib_sources: &[(&str, &str)],
    source: &str,
    classes: &[&str],
) {
    let mut classpath = Vec::new();
    if !lib_sources.is_empty() {
        let lib_out = common::kotlinc_lib_out(lib_sources)
            .unwrap_or_else(|| panic!("{stem}: kotlinc lib compilation failed"));
        classpath.push(lib_out);
    }
    classpath.push(common::stdlib_jar());
    for class in classes {
        if !lib_sources.is_empty() {
            let diffs = common::class_bytes_diffs_against_kotlinc(
                stem,
                lib_sources,
                source,
                class,
                &[class],
            )
            .unwrap_or_else(|| panic!("{stem}/{class}: reference kotlinc unavailable"));
            for diff in diffs {
                diff.unwrap_or_else(|error| panic!("{stem}/{class}: {error}"));
            }
        } else {
            match common::byte_diff_against_kotlinc_cp(stem, source, class, &classpath) {
                Some(Ok(())) => {}
                Some(Err(error)) => panic!("{stem}/{class}: {error}"),
                None => panic!("{stem}/{class}: reference kotlinc unavailable"),
            }
        }
    }
    let output =
        common::compile_and_run_box(source, stem, &classpath, Some(&common::jdk_modules()))
            .unwrap_or_else(|| panic!("{stem}: box runner failed to compile/execute"));
    assert_eq!(output, "OK", "{stem}: unexpected box() output: {output:?}");
}

fn assert_byte_identical_and_ok(stem: &str, source: &str, classes: &[&str]) {
    assert_byte_identical_and_ok_with_deps(stem, &[], source, classes);
}

#[test]
fn top_level_and_member_extension_receivers_match_kotlinc() {
    let source = r#"
fun Double.ext(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun mkDouble(log: StringBuilder): Double {
    log.append("recv_")
    return 1.0
}

class Host {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
    fun Double.memExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"

    fun run(dParam: Double, hostParam: Host, log: StringBuilder): String {
        val dVal = 1.0
        var dVar = 1.0
        val hVal = Host()
        var hVar = Host()
        val r1 = 1.0.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r2 = dParam.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r3 = dVal.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r4 = dVar.ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r5 = mkDouble(log).ext(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r6 = this.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r7 = hostParam.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r8 = hVal.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r9 = hVar.mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r10 = Host().mem(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r11 = 1.0.memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r12 = dVal.memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r13 = dVar.memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        val r14 = mkDouble(log).memExt(b = { log.append("1_"); 2L }(), a = { log.append("0_"); 1 }())
        return "$r1|$r2|$r3|$r4|$r5|$r6|$r7|$r8|$r9|$r10|$r11|$r12|$r13|$r14|$log"
    }
}

fun box(): String {
    val log = StringBuilder()
    val res = Host().run(1.0, Host(), log)
    val expected = "1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_2|1_2|1_2|1_2|1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_0_1_0_1_0_1_0_recv_1_0_1_0_1_0_1_0_1_0_1_0_1_0_1_0_1_0_recv_1_0_"
    return if (res == expected) "OK" else "fail: $res"
}
"#;
    assert_byte_identical_and_ok(
        "ReorderedReceiversTopAndMember",
        source,
        &["Host", "ReorderedReceiversTopAndMemberKt"],
    );
}

#[test]
fn inline_default_smart_cast_safe_call_and_slot_order_match_kotlinc() {
    let source = r#"
object Obj {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
}
fun Obj.extObj(a: Int, b: Long): String = "${a}_${b}"
fun Int.ext(a: Int, b: Long): String = "${this}_${a}_${b}"
fun Double.ext(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun Int?.extNull(a: Int, b: Long): String = "${this}_${a}_${b}"
fun <T> T.extGen(a: Int, b: Long): String = "${this}_${a}_${b}"
fun (() -> Int).extLambda(a: Int, b: Long): String = "${this()}_${a}_${b}"
inline fun Double.inlExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun Double.extDef(a: Int, b: Long, c: Int = 3): String = "${this.toInt()}_${a}_${b}_${c}"
open class Base {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
}
class Sub : Base()

fun mkInt(): Int = 1
fun mkDouble(): Double = 1.0
fun <T> id(x: T): T = x

fun exercise(any: Any, base: Base?, nullableInt: Int?): String {
    val v = 1
    var m = 1
    val s1 = Obj.mem(b = { 2L }(), a = { 1 }())
    val s2 = Obj.extObj(b = { 2L }(), a = { 1 }())
    val s3 = 1.extNull(b = { 2L }(), a = { 1 }())
    val s4 = v.extNull(b = { 2L }(), a = { 1 }())
    val s5 = m.extNull(b = { 2L }(), a = { 1 }())
    val s6 = mkInt().extNull(b = { 2L }(), a = { 1 }())
    val s7 = 1.extGen(b = { 2L }(), a = { 1 }())
    val s8 = 1.0.inlExt(b = { 2L }(), a = { 1 }())
    val s9 = mkDouble().inlExt(b = { 2L }(), a = { 1 }())
    val s10 = run { val tmp = 1.0; tmp }.extGen(b = { val bTmp = 2L; bTmp }(), a = { val aTmp = 1; aTmp }())
    val s11 = run { val t = Sub(); t }.mem(b = { val bTmp = 2L; bTmp }(), a = { val aTmp = 1; aTmp }())
    val s12 = ({ 1 }).extLambda(b = { 2L }(), a = { 1 }())
    val s13 = if (any is Sub) any.mem(b = { 2L }(), a = { 1 }()) else "no"
    val s14 = if (any is Double) any.ext(b = { 2L }(), a = { 1 }()) else "no"
    val s15 = 1.0.extDef(b = { 2L }(), a = { 1 }())
    val s16 = base?.mem(b = { 2L }(), a = { 1 }())
    val s17 = nullableInt?.ext(b = { 2L }(), a = { 1 }())
    val s18 = nullableInt?.extNull(b = { 2L }(), a = { 1 }())
    val s19 = id("hi").extGen(b = { 2L }(), a = { 1 }())
    val s20 = id(Sub()).mem(b = { 2L }(), a = { 1 }())
    return "$s1|$s2|$s3|$s4|$s5|$s6|$s7|$s8|$s9|$s10|$s11|$s12|$s13|$s14|$s15|$s16|$s17|$s18|$s19|$s20"
}

fun box(): String {
    val out = exercise(Sub(), Base(), 9)
    val exp = "1_2|1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1_1_2|1.0_1_2|1_2|1_1_2|1_2|no|1_1_2_3|1_2|9_1_2|9_1_2|hi_1_2|1_2"
    return if (out == exp) "OK" else "fail: $out"
}
"#;
    assert_byte_identical_and_ok(
        "ReorderedReceiversEdgeCases",
        source,
        &["Obj", "Base", "Sub", "ReorderedReceiversEdgeCasesKt"],
    );
}

#[test]
fn unit_unsigned_and_value_class_reordered_receivers_and_args_match_kotlinc() {
    let source = r#"
@JvmInline
value class Box(val v: Int) {
    fun mem(a: Int, b: Long): String = "${v}_${a}_${b}"
}
fun Box.extBox(a: Int, b: Long): String = "${v}_${a}_${b}"
fun Box?.extBoxNull(a: Int, b: Long): String = "${this?.v}_${a}_${b}"
fun <T> T.extGen(a: Int, b: Long): String = "${this}_${a}_${b}"
fun Any.extAny(a: Int, b: Long): String = "${this}_${a}_${b}"
fun takeAny3(a: Any?, b: Long, c: Int): String = "${a}_${b}_${c}"
fun takeInt3(a: Int, b: Long, c: Int): String = "${a}_${b}_${c}"
fun takeUInt3(a: UInt, b: Long, c: Int): String = "${a}_${b}_${c}"
fun takeBoxNull3(a: Box?, b: Long, c: Int): String = "${a?.v}_${b}_${c}"
fun <T> id(x: T): T = x
fun mkUnit(): Unit {}
fun mkBox(): Box = Box(5)
fun mkUInt(): UInt = 5u

fun runAll(anyInt: Any, anyUInt: Any, text: String): String {
    val s1 = Unit.extGen(b = { 2L }(), a = { 1 }())
    val s2 = mkUnit().extGen(b = { 2L }(), a = { 1 }())
    val u = 5u
    val s3 = u.extGen(b = { 2L }(), a = { 1 }())
    val s4 = 5u.extGen(b = { 2L }(), a = { 1 }())
    val s5 = mkUInt().extGen(b = { 2L }(), a = { 1 }())
    val bx = Box(5)
    val s6 = bx.mem(b = { 2L }(), a = { 1 }())
    val s7 = mkBox().mem(b = { 2L }(), a = { 1 }())
    val s8 = bx.extBox(b = { 2L }(), a = { 1 }())
    val s9 = mkBox().extBox(b = { 2L }(), a = { 1 }())
    val s10 = bx.extAny(b = { 2L }(), a = { 1 }())
    val s11 = mkBox().extAny(b = { 2L }(), a = { 1 }())
    val s12 = bx.extBoxNull(b = { 2L }(), a = { 1 }())
    val s13 = mkBox().extBoxNull(b = { 2L }(), a = { 1 }())
    val s14 = takeAny3(b = { 2L }(), a = mkBox(), c = { 3 }())
    val s15 = takeBoxNull3(b = { 2L }(), a = mkBox(), c = { 3 }())
    val s16 = takeAny3(b = { 2L }(), a = id("hello"), c = { 3 }())
    val s17 = if (anyInt is Int) takeInt3(b = { 2L }(), a = anyInt, c = { 3 }()) else "no"
    val s18 = if (anyUInt is UInt) takeUInt3(b = { 2L }(), a = anyUInt, c = { 3 }()) else "no"
    val s19 = takeAny3(b = { 2L }(), a = text, c = { 3 }())
    return "$s1|$s2|$s3|$s4|$s5|$s6|$s7|$s8|$s9|$s10|$s11|$s12|$s13|$s14|$s15|$s16|$s17|$s18|$s19"
}

fun box(): String {
    val out = runAll(7, 8u, "ok")
    val b5 = Box(5).toString()
    val exp = "kotlin.Unit_1_2|kotlin.Unit_1_2|5_1_2|5_1_2|5_1_2|5_1_2|5_1_2|5_1_2|5_1_2|${b5}_1_2|${b5}_1_2|5_1_2|5_1_2|${b5}_2_3|5_2_3|hello_2_3|7_2_3|8_2_3|ok_2_3"
    return if (out == exp) "OK" else "fail: $out"
}
"#;
    assert_byte_identical_and_ok(
        "ReorderedReceiversValues",
        source,
        &["Box", "ReorderedReceiversValuesKt"],
    );
}

#[test]
fn cross_module_dependency_reordered_receivers_match_kotlinc() {
    let lib = r#"
package lib

class DepHost {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
    fun Double.memExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
}

fun Double.depExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun mkDouble(): Double = 1.0
fun mkHost(): DepHost = DepHost()
"#;
    let main = r#"
import lib.*

fun box(): String {
    val hVal = DepHost()
    var hVar = DepHost()
    val dVal = 1.0
    var dVar = 1.0
    val r1 = 1.0.depExt(b = { 2L }(), a = { 1 }())
    val r2 = dVal.depExt(b = { 2L }(), a = { 1 }())
    val r3 = dVar.depExt(b = { 2L }(), a = { 1 }())
    val r4 = mkDouble().depExt(b = { 2L }(), a = { 1 }())
    val r5 = hVal.mem(b = { 2L }(), a = { 1 }())
    val r6 = hVar.mem(b = { 2L }(), a = { 1 }())
    val r7 = mkHost().mem(b = { 2L }(), a = { 1 }())
    val r8 = with(hVal) { dVal.memExt(b = { 2L }(), a = { 1 }()) }
    val r9 = with(hVal) { dVar.memExt(b = { 2L }(), a = { 1 }()) }
    val r10 = with(mkHost()) { mkDouble().memExt(b = { 2L }(), a = { 1 }()) }
    val all = "$r1|$r2|$r3|$r4|$r5|$r6|$r7|$r8|$r9|$r10"
    val exp = "1_1_2|1_1_2|1_1_2|1_1_2|1_2|1_2|1_2|1_1_2|1_1_2|1_1_2"
    return if (all == exp) "OK" else "fail: $all"
}
"#;
    assert_byte_identical_and_ok_with_deps(
        "ReorderedReceiversCrossModule",
        &[("lib.kt", lib)],
        main,
        &["ReorderedReceiversCrossModuleKt"],
    );
}
