//! `map[key]!!.member()` over a map type that delegates `Map` reads `get`'s erased `Object`
//! result. kotlinc checks that value in the slot the call leaves and narrows it afterwards
//! (`invokevirtual get; dup; checkNotNull; checkcast`), as for any erased result.

use super::common;

const DEPENDENCY: &str = "\
interface Value {\n\
    fun text(): String\n\
}\n\
\n\
data class Table(private val map: Map<String, Value>) : Value, Map<String, Value> by map {\n\
    override fun text(): String = \"\"\n\
}\n\
";

const USE: &str = "\
fun indexed(table: Table): String = table[\"version\"]!!.text()\n\
\n\
fun called(table: Table): String = table.get(\"version\")!!.text()\n\
\n\
fun kept(table: Table): Value = table[\"version\"]!!\n\
";

#[test]
fn a_checked_erased_member_result_is_narrowed_after_the_check() {
    let library =
        common::kotlinc_library(DEPENDENCY).expect("reference kotlinc builds the dependency");
    let classes = common::classes_against_kotlinc_module_cp(&[("Use.kt", USE)], &[library]);
    assert!(
        classes.reference.contains_key("UseKt"),
        "kotlinc writes UseKt"
    );
    assert_eq!(classes.differences(), Vec::<String>::new());
}
