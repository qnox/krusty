//! Reading an inherited or delegated property on a class that also implements a mapped Kotlin
//! collection/map/CharSequence interface must dispatch using only the property's own overridden
//! declaration policy (both within one file and across files).

use super::common;

fn assert_module_matches_kotlinc_and_runs_ok(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
    assert_eq!(
        common::compile_and_run_files_with_stdlib(sources).as_deref(),
        Some("OK")
    );
}

#[test]
fn single_file_inherited_delegated_and_direct_collection_properties_match_kotlinc() {
    assert_module_matches_kotlinc_and_runs_ok(&[(
        "Main.kt",
        r#"open class A1 {
    open val size: Int = 56
}

class A2 : A1(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

open class MultiA {
    open val size: Int = 11
}

open class MultiB : MultiA() {
    override val size: Int = 22
}

class MultiC : MultiB(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

open class MapBase {
    open val size: Int = 1
    open val keys: Set<String> = setOf("k")
    open val entries: Set<Map.Entry<String, Int>> = emptySet()
    open val values: Collection<Int> = listOf(7)
}

class MapSub : MapBase(), Map<String, Int> {
    override fun isEmpty() = true
    override fun containsKey(key: String) = false
    override fun containsValue(value: Int) = false
    override fun get(key: String): Int? = null
}

open class CharBase {
    open val length: Int = 3
    open operator fun get(index: Int): Char = 'z'
}

class CharSub : CharBase(), CharSequence {
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = this
}

interface SizeIface {
    val size: Int get() = 44
}

class SizeIfaceImpl : SizeIface

class Delegated(d: SizeIface) : SizeIface by d, Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

open class CollBase : Collection<String> {
    override val size: Int = 33
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

class CollSub : CollBase()

fun box(): String {
    if (A2().size != 56) return "fail a2"
    if (MultiC().size != 22) return "fail multic"
    val m = MapSub()
    if (m.size != 1 || m.keys != setOf("k") || m.entries != emptySet<Any>() || m.values != listOf(7)) {
        return "fail map"
    }
    if (CharSub().length != 3) return "fail char"
    if (Delegated(SizeIfaceImpl()).size != 44) return "fail delegated"
    if (CollSub().size != 33) return "fail collsub"
    return "OK"
}
"#,
    )]);
}

#[test]
fn cross_file_collection_and_plain_base_properties_match_kotlinc() {
    assert_module_matches_kotlinc_and_runs_ok(&[
        (
            "Base.kt",
            r#"open class CrossColl : MutableCollection<String> {
    override val size: Int = 56
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): MutableIterator<String> = mutableListOf<String>().iterator()
    override fun add(element: String) = false
    override fun addAll(elements: Collection<String>) = false
    override fun clear() {}
    override fun remove(element: String) = false
    override fun removeAll(elements: Collection<String>) = false
    override fun retainAll(elements: Collection<String>) = false
}

open class CrossPlain {
    open val size: Int = 78
}
"#,
        ),
        (
            "Main.kt",
            r#"class SubCrossColl : CrossColl()

class SubCrossPlain : CrossPlain(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

fun box(): String {
    if (CrossColl().size != 56) return "fail crossColl"
    if (SubCrossColl().size != 56) return "fail subCrossColl"
    if (SubCrossPlain().size != 78) return "fail subCrossPlain"
    return "OK"
}
"#,
        ),
    ]);
}
