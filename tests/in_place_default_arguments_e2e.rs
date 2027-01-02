//! An argument of an inline call that omits arguments of its own is still evaluated in place:
//! kotlinc's `InplaceArgumentsMethodTransformer` moves its body to the callee's first load, and the
//! `$default` call stores nothing (its omitted arguments are the zero, mask and marker constants).
//! Storing the operand instead leaves two stores and reloads that the transformer would remove, and
//! numbers every later local two slots higher.

use super::common;

#[test]
fn an_inline_set_operand_that_omits_default_arguments_stays_in_place() {
    common::assert_class_code_matches_kotlinc(
        "InPlaceDefaultArguments",
        "\
class Entry(val name: String, val count: Int = 0, val label: String? = null)\n\
fun make(name: String, count: Int = 0, label: String? = null) = Entry(name, count, label)\n\
class Factory { fun make(name: String, count: Int = 0) = Entry(name, count) }\n\
\n\
fun constructor(entries: MutableMap<String, Entry>, key: String) { entries[key] = Entry(key) }\n\
fun partial(entries: MutableMap<String, Entry>, key: String) { entries[key] = Entry(key, label = \"x\") }\n\
fun function(entries: MutableMap<String, Entry>, key: String) { entries[key] = make(key) }\n\
fun member(entries: MutableMap<String, Entry>, key: String, factory: Factory) { entries[key] = factory.make(key) }\n\
fun later(entries: MutableMap<String, Entry>, keys: List<String>): Int {\n\
    keys.forEach { key -> entries[key] = Entry(key) }\n\
    val total = keys.map { it.length }.sum()\n\
    return total\n\
}\n",
        "InPlaceDefaultArgumentsKt",
    );
}
