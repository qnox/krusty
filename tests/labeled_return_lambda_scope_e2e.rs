//! kotlinc inlines a lambda that returns through a label so that each early `return@label` jumps
//! to the end of the inlined body, past the `nop` the lambda's own return became. A multi-line
//! tail value keeps its closing line, and a local the body declares is listed after the lambda's
//! `$i$a` marker, so its range ends where the returns join.

use super::common;

#[test]
fn labeled_returns_join_after_the_lambda_own_return_like_kotlinc() {
    const SRC: &str = r#"class Row(val id: String, val name: String)
class Item(val id: String, val name: String?, val fields: Any?)

fun guarded(l: List<Item>): List<Row> = l.mapNotNull {
    if (it.id == "x") return@mapNotNull null
    Row(
        id = it.id,
        name = "n",
    )
}

fun elvis(l: List<Item>): List<Row> = l.mapNotNull {
    val n = it.name ?: return@mapNotNull null
    Row(
        id = it.id,
        name = n,
    )
}

fun elvisOneLine(l: List<Item>): List<Row> = l.mapNotNull {
    val n = it.name ?: return@mapNotNull null
    Row(it.id, n)
}

fun castElvis(l: List<Item>): List<Row> = l.mapNotNull {
    val fields = it.fields as? Map<String, Any> ?: return@mapNotNull null
    Row(
        id = it.id,
        name = fields.size.toString(),
    )
}

fun inLet(i: Item): Row? = i.name?.let { n ->
    if (n.isEmpty()) return@let null
    val id = i.id
    Row(
        id = id,
        name = n,
    )
}

fun explicitTail(l: List<String>): List<String> = l.mapNotNull {
    if (it.isEmpty()) return@mapNotNull null
    return@mapNotNull it.trim()
}

fun explicitMultilineTail(l: List<String>): List<String> = l.mapNotNull {
    if (it.isEmpty()) return@mapNotNull null
    return@mapNotNull it
        .trim()
}

fun branchTail(l: List<Item>): List<Row> = l.map { item ->
    if (item.id == "x") {
        Row(item.id, "x")
    } else {
        Row(item.id, "y")
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("LabeledReturnLambdaScope.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
