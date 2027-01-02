//! A `super` call to a member renamed by `@JvmName` enters the annotated JVM name, for both
//! plain and value-class signatures, in one file and across files.

use super::common;

#[test]
fn super_calls_to_jvm_name_members_run_across_files_and_in_one_file() {
    let sources = [
        (
            "a.kt",
            "package sa\n\
             \n\
             @JvmInline\n\
             value class V(val s: String)\n\
             \n\
             open class Base {\n\
             \x20   @JvmName(\"jn\")\n\
             \x20   fun jn0(v: String): String = v\n\
             \n\
             \x20   @JvmName(\"jnv\")\n\
             \x20   fun jnv0(v: V): V = v\n\
             }\n",
        ),
        (
            "b.kt",
            "package sa\n\
             \n\
             class C : Base() {\n\
             \x20   fun j(): String = super.jn0(\"jn\")\n\
             \x20   fun jv(): String = super.jnv0(V(\"jnv\")).s\n\
             }\n\
             \n\
             open class LocalBase {\n\
             \x20   @JvmName(\"jn\")\n\
             \x20   fun jn0(v: String): String = v\n\
             \n\
             \x20   @JvmName(\"jnv\")\n\
             \x20   fun jnv0(v: V): V = v\n\
             }\n\
             \n\
             class LocalC : LocalBase() {\n\
             \x20   fun j(): String = super.jn0(\"local\")\n\
             \x20   fun jv(): String = super.jnv0(V(\"localv\")).s\n\
             }\n\
             \n\
             fun box(): String {\n\
             \x20   val c = C()\n\
             \x20   val lc = LocalC()\n\
             \x20   val got = \"${c.j()} ${c.jv()} ${lc.j()} ${lc.jv()}\"\n\
             \x20   return if (got == \"jn jnv local localv\") \"OK\" else got\n\
             }\n",
        ),
    ];
    common::expect_box_ok_files_with_stdlib(&sources, "SuperCallJvmName");
}

#[test]
fn super_calls_to_plain_jvm_name_members_match_kotlinc_bytes() {
    let sources = [
        (
            "a.kt",
            "package sa\n\
             \n\
             open class Base {\n\
             \x20   @JvmName(\"jn\")\n\
             \x20   fun jn0(v: String): String = v\n\
             }\n",
        ),
        (
            "b.kt",
            "package sa\n\
             \n\
             class C : Base() {\n\
             \x20   fun j(): String = super.jn0(\"jn\")\n\
             }\n",
        ),
    ];
    let classes = common::classes_against_kotlinc_module(&sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}
