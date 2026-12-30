//! A conditional whose branches produce the consumer's type casts a bridged Java call's result once,
//! to what the consumer needs, not to the call's own type and then to the consumer's. The bridged
//! `Map.getOrDefault` is JVM-only, so the program stays out of the shared portable inventory;
//! `ConditionalBranchCastsErasedResultOnce.kt` covers the portable generic form.

use super::common;

#[test]
fn a_conditional_casts_a_bridged_call_result_once() {
    let src = "fun interpolate(value: String, env: Map<String, String>): String =\n\
                 Regex(\"x\").replace(value) { match ->\n\
                     if (match.value == \"x\") {\n\
                         env.getOrDefault(\"a\", \"d\")\n\
                     } else {\n\
                         env[\"b\"] ?: throw IllegalArgumentException(\"missing\")\n\
                     }\n\
                 }\n\
             \n\
             fun pick(flag: Boolean, env: Map<String, String>): CharSequence =\n\
                 if (flag) env.getOrDefault(\"a\", \"d\") else \"other\"\n\
             \n\
             fun box(): String {\n\
                 if (interpolate(\"x\", mapOf(\"a\" to \"A\")) != \"A\") return \"interpolate\"\n\
                 if (interpolate(\"x\", mapOf()) != \"d\") return \"default\"\n\
                 if (pick(true, mapOf(\"a\" to \"A\")).toString() != \"A\") return \"pick\"\n\
                 if (pick(false, mapOf()).toString() != \"other\") return \"other\"\n\
                 return \"OK\"\n\
             }\n";
    common::expect_box_ok_with_stdlib(src, "ConditionalBranchBridgedResult");
}
