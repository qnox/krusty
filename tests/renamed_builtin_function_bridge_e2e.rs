//! Renamed builtin functions whose implementation result erases to a narrower JVM reference
//! than the overridden declaration (for example `MutableList<String>.removeAt(Int): String`
//! realized as `remove(Int)`) emit kotlinc's two-method special-bridge pair: the `final` special
//! bridge returning the narrower concrete result (with its generic `Signature` when parameterized),
//! followed by an ordinary `synthetic` `Object` bridge forwarding to it.

use super::common;

const DIRECT_SOURCE: &str = r#"
class DirectStringList : MutableList<String> {
    private val backing = ArrayList<String>()

    override val size: Int get() = backing.size
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun contains(element: String): Boolean = backing.contains(element)
    override fun iterator(): MutableIterator<String> = backing.iterator()
    override fun containsAll(elements: Collection<String>): Boolean = backing.containsAll(elements)
    override fun get(index: Int): String = backing[index]
    override fun indexOf(element: String): Int = backing.indexOf(element)
    override fun lastIndexOf(element: String): Int = backing.lastIndexOf(element)
    override fun add(element: String): Boolean = backing.add(element)
    override fun remove(element: String): Boolean = backing.remove(element)
    override fun addAll(elements: Collection<String>): Boolean = backing.addAll(elements)
    override fun addAll(index: Int, elements: Collection<String>): Boolean = backing.addAll(index, elements)
    override fun removeAll(elements: Collection<String>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<String>): Boolean = backing.retainAll(elements)
    override fun clear() = backing.clear()
    override fun set(index: Int, element: String): String = backing.set(index, element)
    override fun add(index: Int, element: String) = backing.add(index, element)
    override fun removeAt(index: Int): String = backing.removeAt(index)
    override fun listIterator(): MutableListIterator<String> = backing.listIterator()
    override fun listIterator(index: Int): MutableListIterator<String> = backing.listIterator(index)
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<String> = backing.subList(fromIndex, toIndex)
}

fun box(): String {
    val direct = DirectStringList()
    direct.add("O")
    direct.add("K")
    val first = direct.removeAt(0)
    val erased: Any? = (direct as MutableList<*>).removeAt(0)
    return if (first == "O" && erased == "K" && direct.isEmpty()) "OK" else "fail:$first:$erased"
}
"#;

const DELEGATED_SOURCE: &str = r#"
package bridges

class StringList(items: ArrayList<String>) : MutableList<String> by items

class NestedList(items: ArrayList<List<String>>) : MutableList<List<String>> by items

class BoundedList<T : Number>(items: ArrayList<T>) : MutableList<T> by items

fun box(): String {
    val sl = StringList(arrayListOf("O", "X"))
    if (sl.removeAt(0) != "O") return "fail-sl"
    if ((sl as MutableList<*>).removeAt(0) != "X") return "fail-sl-erased"

    val nl = NestedList(arrayListOf(listOf("K")))
    if (nl.removeAt(0) != listOf("K")) return "fail-nl"

    val bl = BoundedList(arrayListOf(7))
    if (bl.removeAt(0).toInt() != 7) return "fail-bl"
    return "OK"
}
"#;

#[test]
fn direct_renamed_builtin_function_matches_kotlinc() {
    let classes =
        common::classes_against_kotlinc_module(&[("DirectRenamedRemoveAt.kt", DIRECT_SOURCE)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(DIRECT_SOURCE, "DirectRenamedRemoveAt");
}

#[test]
fn delegated_renamed_builtin_remove_bridges_match_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "DelegatedRenamedRemoveAt.kt",
        DELEGATED_SOURCE,
    )]);
    for class in [
        "bridges/StringList",
        "bridges/NestedList",
        "bridges/BoundedList",
    ] {
        let (reference_decls, krusty_decls) = classes
            .method_declarations(class)
            .unwrap_or_else(|| panic!("both compilers write {class}"));
        let filter_removes = |lines: &[String]| -> Vec<String> {
            lines
                .iter()
                .filter(|decl| decl.contains(" remove(int)"))
                .cloned()
                .collect()
        };
        let expected_removes = filter_removes(&reference_decls);
        assert_eq!(expected_removes.len(), 2, "{class}: {expected_removes:?}");
        assert_eq!(
            filter_removes(&krusty_decls),
            expected_removes,
            "{class} remove declarations",
        );

        let (reference_blocks, krusty_blocks) = classes.method_blocks(class);
        let find_blocks = |blocks: &[(String, String)]| -> Vec<(String, String)> {
            blocks
                .iter()
                .filter(|(decl, _)| decl.contains(" remove(int)"))
                .cloned()
                .collect()
        };
        let expected_blocks = find_blocks(&reference_blocks);
        assert_eq!(expected_blocks.len(), 2, "{class} remove blocks");
        assert_eq!(find_blocks(&krusty_blocks), expected_blocks, "{class}");
    }
    common::expect_box_ok_with_stdlib(DELEGATED_SOURCE, "DelegatedRenamedRemoveAt");
}
