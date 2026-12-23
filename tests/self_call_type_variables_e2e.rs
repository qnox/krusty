//! A call to a declaration from inside that declaration infers FRESH type variables.
//!
//! Type-parameter identities are declaration-owned, so inside `class Cell<E>` the constructor's
//! `E` and the class body's `E` are the same symbol. Kotlin still gives every call its own type
//! variable: `Cell(next)` with `next: E` constrains a fresh `E'` by the enclosing, fixed `E` and
//! solves `E' := E`. Reading that constraint as `E` against itself (no evidence) left the call's
//! variable unconstrained, so with no expected type it defaulted:
//!
//! ```text
//! error: return type mismatch: expected 'Cell<E>', actual 'Cell<Any?>'.
//! ```
//!
//! A generic function calling itself (`fun <V> V.chain()` calling `chain()` on its implicit
//! receiver) had the same conflation, reported as `cannot infer type for type parameter 'V'`.

use super::common;

/// The constructed class is byte-identical to kotlinc's: the call's solution `Cell<E>` is what the
/// local's signature and the returned value carry.
#[test]
fn an_enclosing_constructor_call_emits_the_same_class_as_kotlinc() {
    let source = "class Cell<E>(val item: E) {\n\
    fun same(next: E): Cell<E> {\n\
        val made = Cell(next)\n\
        return made\n\
    }\n\
    fun nested(next: E): Cell<Cell<E>> {\n\
        val inner = Cell(next)\n\
        return Cell(inner)\n\
    }\n\
}\n";
    let Some(result) = common::byte_diff_against_kotlinc_cp(
        "SelfConstructorCell",
        source,
        "Cell",
        &[common::stdlib_jar()],
    ) else {
        return;
    };
    result.unwrap();
}

/// The reported program: a generic tree whose builder methods construct `Tree(label)` inside
/// `Tree<T>` and whose companion constructs `Tree(root)` with its own `<T>`.
#[test]
fn the_generic_tree_builder_constructs_its_own_nodes() {
    let tree = "class TreeNode<T>(val value: T, var next: TreeNode<T>?, val first: TreeNode<T>?)\n\
\n\
class Tree<T>(val value: T) {\n\
    private var firstChild: Tree<T>? = null\n\
    private var lastChild: Tree<T>? = null\n\
    private var sibling: Tree<T>? = null\n\
\n\
    fun child(label: T, init: Tree<T>.() -> Unit): Tree<T> {\n\
        val node = Tree(label)\n\
        node.init()\n\
        appendChild(node)\n\
        return node\n\
    }\n\
\n\
    fun leaf(label: T): Tree<T> {\n\
        val node = Tree(label)\n\
        appendChild(node)\n\
        return node\n\
    }\n\
\n\
    private fun appendChild(node: Tree<T>) {\n\
        val tail = lastChild\n\
        if (tail == null) {\n\
            firstChild = node\n\
        } else {\n\
            tail.sibling = node\n\
        }\n\
        lastChild = node\n\
    }\n\
\n\
    fun walk(visit: (T, Int) -> Unit, depth: Int) {\n\
        visit(value, depth)\n\
        var c = firstChild\n\
        while (c != null) {\n\
            c.walk(visit, depth + 1)\n\
            c = c.sibling\n\
        }\n\
    }\n\
\n\
    fun walk(visit: (T, Int) -> Unit) {\n\
        walk(visit, 0)\n\
    }\n\
\n\
    companion object {\n\
        fun <T> of(root: T, init: Tree<T>.() -> Unit): Tree<T> {\n\
            val t = Tree(root)\n\
            t.init()\n\
            return t\n\
        }\n\
    }\n\
}\n";
    let main = "fun indent(d: Int): String {\n\
    var s = \"\"\n\
    var i = 0\n\
    while (i < d) {\n\
        s += \"  \"\n\
        i++\n\
    }\n\
    return s\n\
}\n\
\n\
fun box(): String {\n\
    val t = Tree.of(\"root\") {\n\
        child(\"alpha\") {\n\
            leaf(\"alpha-1\")\n\
            child(\"alpha-2\") {\n\
                leaf(\"alpha-2-a\")\n\
            }\n\
        }\n\
        child(\"beta\") {\n\
            leaf(\"beta-1\")\n\
        }\n\
        leaf(\"gamma\")\n\
    }\n\
    val out = StringBuilder()\n\
    t.walk({ v, d -> out.append(indent(d)).append(v).append('|') })\n\
    val walked = out.toString()\n\
    val expected = \"root|  alpha|    alpha-1|    alpha-2|      alpha-2-a|  beta|    beta-1|  gamma|\"\n\
    return if (walked == expected) \"OK\" else \"FAIL: \" + walked\n\
}\n";
    let sources = [("Tree.kt", tree), ("Main.kt", main)];
    assert_eq!(
        common::kotlinc_box_files_result(&sources, "MainKt"),
        "OK",
        "kotlinc reference"
    );
    common::expect_box_ok_files_with_stdlib(&sources, "self_constructor_tree");
}
