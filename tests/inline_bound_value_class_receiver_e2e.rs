//! Bound callable references to value classes passed to inline functions unbox boxed
//! reference-underlying receivers into the adapter's erased carrier before the inline frame
//! begins, while keeping boxed receivers intact for extensions whose declared receiver is `Any`.

use super::common;

fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn inline_bound_value_class_receivers_match_kotlinc() {
    assert_module_matches_kotlinc(&[
        (
            "Lib.kt",
            "inline fun foo(init: () -> String): String = init()\n",
        ),
        (
            "Main.kt",
            "@JvmInline\n\
             value class IcAny(val a: Any?) {\n\
             \x20   fun simple(): String = a?.toString() ?: \"null\"\n\
             }\n\
             \n\
             @JvmInline\n\
             value class IcStr(val s: String) {\n\
             \x20   fun simple(): String = s\n\
             }\n\
             \n\
             @JvmInline\n\
             value class IcInt(val i: Int) {\n\
             \x20   fun simple(): String = i.toString()\n\
             }\n\
             \n\
             @JvmInline\n\
             value class IcOverIcAny(val o: IcAny) {\n\
             \x20   fun simple(): String = o.toString()\n\
             }\n\
             \n\
             fun IcAny?.vcNullableExt(): String = this.toString()\n\
             fun Any?.anyNullableExt(): String = this.toString()\n\
             fun IcStr?.strNullableExt(): String = this?.s ?: \"null\"\n\
             \n\
             fun testBangSimple(a: IcAny?): String = \"r=\" + foo(a!!::simple)\n\
             \n\
             fun testSmartCast(a: IcAny?): String =\n\
             \x20   if (a != null) foo(a::simple) else \"null\"\n\
             \n\
             fun testNestedBangSimple(o: IcOverIcAny?): String = \"r=\" + foo(o!!::simple)\n\
             \n\
             fun testVcNullableExt(a: IcAny?): String = foo(a::vcNullableExt)\n\
             \n\
             fun testAnyNullableExt(a: IcAny?): String = foo(a::anyNullableExt)\n\
             \n\
             fun testStrBangSimple(s: IcStr?): String = \"r=\" + foo(s!!::simple)\n\
             \n\
             fun testStrNullableExt(s: IcStr?): String = foo(s::strNullableExt)\n\
             \n\
             fun testSmartCastInt(i: IcInt?): String =\n\
             \x20   if (i != null) foo(i::simple) else \"null\"\n\
             \n\
             fun box(): String {\n\
             \x20   val a = IcAny(1)\n\
             \x20   val o = IcOverIcAny(IcAny(2))\n\
             \x20   val s = IcStr(\"ok\")\n\
             \x20   val i = IcInt(3)\n\
             \x20   if (testBangSimple(a) != \"r=1\") return \"Fail1\"\n\
             \x20   if (testSmartCast(a) != \"1\") return \"Fail2\"\n\
             \x20   if (testNestedBangSimple(o) != \"r=IcAny(a=2)\") return \"Fail3\"\n\
             \x20   if (testVcNullableExt(null) != \"null\") return \"Fail4\"\n\
             \x20   if (testAnyNullableExt(a) != \"IcAny(a=1)\") return \"Fail5\"\n\
             \x20   if (testStrBangSimple(s) != \"r=ok\") return \"Fail6\"\n\
             \x20   if (testStrNullableExt(null) != \"null\") return \"Fail7\"\n\
             \x20   if (testSmartCastInt(i) != \"3\") return \"Fail8\"\n\
             \x20   return \"OK\"\n\
             }\n",
        ),
    ]);
}

#[test]
fn inline_bound_value_class_receiver_to_any_extension_preserves_box() {
    let source = "inline fun foo(init: () -> String): String = init()\n\
                  \n\
                  @JvmInline\n\
                  value class IcAny(val a: Any?)\n\
                  \n\
                  fun Any.anyExt(): String = this.toString()\n\
                  \n\
                  fun test(a: IcAny?): String = foo(a!!::anyExt)\n\
                  \n\
                  fun box(): String {\n\
                  \x20   val result = test(IcAny(\"v\"))\n\
                  \x20   return if (result == \"IcAny(a=v)\") \"OK\" else \"Fail: $result\"\n\
                  }\n";
    assert_eq!(common::Fixture::new().run_box(source), "OK");
}
