use super::common;

const LIBRARY: &str = r#"
interface Sink {
    class Item(val name: String)
    fun add(label: String, vararg items: Item): String
    fun words(vararg words: String): String
    fun <T> pick(vararg values: T): T
}
"#;

const MAIN: &str = r#"
class Collector : Sink {
    override fun add(label: String, vararg items: Sink.Item): String = label + items.joinToString("") { it.name }
    override fun words(vararg words: String): String = words.joinToString("+")
    override fun <T> pick(vararg values: T): T = values[0]
}

fun box(): String {
    val sink: Sink = Collector()
    if (sink.add("a", Sink.Item("b"), Sink.Item("c")) != "abc") return "add"
    if (sink.words("x", "y") != "x+y") return "words"
    if (sink.pick("p", "q") != "p") return "pick"
    return "OK"
}
"#;

/// A source `vararg` parameter overrides a vararg parameter a dependency's Kotlin metadata declares
/// (`Array<out T>` there, the plain packed array in source), as kotlinc matches them.
#[test]
fn a_source_vararg_overrides_a_library_vararg() {
    let Some(result) = common::expect_box_run_against_kotlinc(LIBRARY, MAIN) else {
        return;
    };
    assert_eq!(result, "OK");
}
