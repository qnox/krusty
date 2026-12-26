//! `@InlineOnly` non-extension arguments passed as plain caller locals are evaluated by
//! `kotlinc`'s `ExpressionCodegen.genOrGetLocal`, which emits any boxing/unboxing/cast before
//! the call's own line mark without emitting a separate line number for loading the local.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)], main_class: &str) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    let reference = common::kotlinc_box_files_result(sources, main_class);
    assert_eq!(reference, "OK", "kotlinc runs the fixture");
    let krusty = common::compile_and_run_files_with_stdlib(sources).expect("krusty runs fixture");
    assert_eq!(krusty, reference);
}

#[test]
fn inline_only_local_argument_lines_match_kotlinc() {
    assert_module_matches_kotlinc(
        &[(
            "Main.kt",
            "interface I<T, R> {\n\
             \x20   fun fGetOrNull(x: T): R\n\
             \x20   fun fGetOrNullBlock(x: T): R\n\
             \x20   fun fGetOrNullMultiLine(x: T): R\n\
             \x20   fun fGetOrThrowMultiLine(x: T): R\n\
             \x20   fun fGetOrDefaultMultiLine(x: T): R\n\
             \x20   fun fCustomInline(x: T): R\n\
             \x20   fun fToString(x: T): String\n\
             }\n\
             \n\
             @JvmInline\n\
             value class V(val s: String)\n\
             \n\
             class Holder<T>(val x: T)\n\
             \n\
             inline fun customInline(r: Result<Any?>): Any? = r.getOrNull()\n\
             \n\
             class C : I<Result<Any?>, Any?> {\n\
             \x20   override fun fGetOrNull(x: Result<Any?>): Any? = x.getOrNull()\n\
             \n\
             \x20   override fun fGetOrNullBlock(x: Result<Any?>): Any? {\n\
             \x20       val a = 1\n\
             \x20       return x.getOrNull()\n\
             \x20   }\n\
             \n\
             \x20   override fun fGetOrNullMultiLine(x: Result<Any?>): Any? =\n\
             \x20       x\n\
             \x20           .getOrNull()\n\
             \n\
             \x20   override fun fGetOrThrowMultiLine(x: Result<Any?>): Any? =\n\
             \x20       x\n\
             \x20           .getOrThrow()\n\
             \n\
             \x20   override fun fGetOrDefaultMultiLine(x: Result<Any?>): Any? =\n\
             \x20       x\n\
             \x20           .getOrDefault(\"d\")\n\
             \n\
             \x20   override fun fCustomInline(x: Result<Any?>): Any? = customInline(x)\n\
             \n\
             \x20   override fun fToString(x: Result<Any?>): String = x.toString()\n\
             }\n\
             \n\
             fun castGetOrNull(x: Any): Any? = (x as Result<Any?>).getOrNull()\n\
             \n\
             fun smartCastResult(x: Result<Any?>?): Any? {\n\
             \x20   if (x == null) return null\n\
             \x20   return x.getOrNull()\n\
             }\n\
             \n\
             fun fromGenericField(h: Holder<Result<Any?>>): Any? = h.x.getOrNull()\n\
             \n\
             fun printResult(r: Result<Any?>) {\n\
             \x20   println(\n\
             \x20       r\n\
             \x20   )\n\
             }\n\
             \n\
             fun printV(v: V) {\n\
             \x20   println(\n\
             \x20       v\n\
             \x20   )\n\
             }\n\
             \n\
             fun printVNull(v: V?) {\n\
             \x20   println(\n\
             \x20       v\n\
             \x20   )\n\
             }\n\
             \n\
             fun printUInt(u: UInt) {\n\
             \x20   println(\n\
             \x20       u\n\
             \x20   )\n\
             }\n\
             \n\
             fun printByte(b: Byte) {\n\
             \x20   println(\n\
             \x20       b\n\
             \x20   )\n\
             }\n\
             \n\
             fun printSmartCastInt(i: Int?) {\n\
             \x20   if (i != null) {\n\
             \x20       println(\n\
             \x20           i\n\
             \x20       )\n\
             \x20   }\n\
             }\n\
             \n\
             fun box(): String {\n\
             \x20   val c: I<Result<Any?>, Any?> = C()\n\
             \x20   val ok = Result.success<Any?>(\"OK\")\n\
             \x20   val fail = Result.failure<Any?>(IllegalStateException())\n\
             \x20   if (c.fGetOrNull(ok) != \"OK\") return \"fail1\"\n\
             \x20   if (c.fGetOrNullBlock(ok) != \"OK\") return \"fail2\"\n\
             \x20   if (c.fGetOrNullMultiLine(fail) != null) return \"fail3\"\n\
             \x20   if (c.fGetOrThrowMultiLine(ok) != \"OK\") return \"fail4\"\n\
             \x20   if (c.fGetOrDefaultMultiLine(fail) != \"d\") return \"fail5\"\n\
             \x20   if (c.fCustomInline(ok) != \"OK\") return \"fail6\"\n\
             \x20   if (!c.fToString(ok).contains(\"OK\")) return \"fail7\"\n\
             \x20   if (castGetOrNull(ok) != \"OK\") return \"fail8\"\n\
             \x20   if (smartCastResult(ok) != \"OK\") return \"fail9\"\n\
             \x20   if (fromGenericField(Holder(ok)) != \"OK\") return \"fail10\"\n\
             \x20   printResult(ok)\n\
             \x20   printV(V(\"v\"))\n\
             \x20   printVNull(null)\n\
             \x20   printUInt(1u)\n\
             \x20   printByte(2)\n\
             \x20   printSmartCastInt(3)\n\
             \x20   return \"OK\"\n\
             }\n",
        )],
        "MainKt",
    );
}
