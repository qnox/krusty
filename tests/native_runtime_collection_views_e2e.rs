//! A list or a set the runtime made, typed by one of the library's abstract collection classes.
//!
//! PLATFORM-SPECIFIC: on the JVM `ArrayList` and `HashSet` are `java.util` classes, which extend
//! no Kotlin abstract collection, so the program does not type check there.

use super::common::expect_native_box;

#[test]
fn a_runtime_collection_answers_through_an_abstract_collection_class() {
    let source = r#"
fun box(): String {
    val deque = ArrayDeque<Int>()
    deque.add(3)
    if (deque.size != 1) return "deque"
    val list = ArrayList<Int>()
    list.add(1)
    list.add(2)

    val collection: AbstractCollection<Int> = list
    if (collection.size != 2 || collection.isEmpty()) return "AbstractCollection size"
    if (!collection.contains(1) || !collection.containsAll(listOf(2))) return "AbstractCollection"

    val mutable: AbstractMutableList<Int> = list
    mutable.add(4)
    if (mutable.size != 3 || mutable[2] != 4) return "AbstractMutableList add"
    if (mutable.indexOf(4) != 2) return "AbstractMutableList indexOf"
    if (!mutable.remove(4) || mutable.size != 2) return "AbstractMutableList remove"
    val set: AbstractMutableSet<Int> = hashSetOf(1)
    if (!set.add(3) || set.add(3)) return "AbstractMutableSet add"
    if (set.size != 2 || !set.contains(3)) return "AbstractMutableSet"
    if (!set.remove(3) || set.size != 1) return "AbstractMutableSet remove"
    if (!set.addAll(listOf(4)) || set.size != 2) return "AbstractMutableSet addAll"
    val linked: AbstractMutableSet<Int> = linkedSetOf(1)
    if (!linked.add(2) || linked.size != 2) return "linkedSetOf"
    val plain = mutableSetOf(1) as AbstractMutableSet<Int>
    if (!plain.add(2) || plain.size != 2) return "mutableSetOf"
    return "OK"
}
"#;
    expect_native_box(source, "RuntimeCollectionViews", "OK");
}
