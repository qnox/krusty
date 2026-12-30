//! kotlinc moves the `new`/`dup` that FixStack saved to its constructor call only once the whole
//! suspend method is transformed, after it allocated the continuation and result locals. The
//! temporaries that pass declares therefore sit above those locals, also when the saved stack
//! belongs to an inline lambda body.

use super::common;

#[test]
fn a_constructor_saved_across_an_inline_call_in_a_lambda_body_takes_slots_above_the_continuation() {
    const SRC: &str = r#"class Item(val id: String, val name: String)

class Source {
    suspend fun load(item: Item, key: String): List<String> = listOf(item.id)
}

class Entry(val id: String, val name: String, val values: List<String> = emptyList())

class Loader {
    suspend fun fetch(items: List<Item>, source: Source): List<Entry> =
        items.mapNotNull { item ->
            val loaded = source.load(item, "a")
            Entry(item.id, item.name, loaded.map { it.trim() })
        }
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("LambdaBodyUninitializedStores.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
