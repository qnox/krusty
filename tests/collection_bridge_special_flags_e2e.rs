//! Differential bytecode checks for collection bridge special flags and declared Void returns.

use super::common;

const COLLECTION_BRIDGES_SOURCE: &str = r#"
private object EmptyMapCase : Map<Any, Nothing> {
    override val size: Int get() = 0
    override fun isEmpty(): Boolean = true
    override fun containsKey(key: Any): Boolean = false
    override fun containsValue(value: Nothing): Boolean = false
    override fun get(key: Any): Nothing? = null
    override val entries: Set<Map.Entry<Any, Nothing>> get() = throw UnsupportedOperationException()
    override val keys: Set<Any> get() = throw UnsupportedOperationException()
    override val values: Collection<Nothing> get() = throw UnsupportedOperationException()
}

private object NotEmptyMutableMapCase : MutableMap<Any, Int> {
    override fun containsKey(key: Any): Boolean = true
    override fun containsValue(value: Int): Boolean = true
    override fun get(key: Any): Int = 1
    override fun remove(key: Any): Int = 1
    override val size: Int get() = 0
    override fun isEmpty(): Boolean = true
    override fun put(key: Any, value: Int): Int? = throw UnsupportedOperationException()
    override fun putAll(from: Map<out Any, Int>): Unit = throw UnsupportedOperationException()
    override fun clear(): Unit = throw UnsupportedOperationException()
    override val entries: MutableSet<MutableMap.MutableEntry<Any, Int>> get() = throw UnsupportedOperationException()
    override val keys: MutableSet<Any> get() = throw UnsupportedOperationException()
    override val values: MutableCollection<Int> get() = throw UnsupportedOperationException()
}

private object EmptyStringMapNullableCase : Map<String, Nothing> {
    override val size: Int get() = 0
    override fun isEmpty(): Boolean = true
    override fun containsKey(key: String): Boolean = false
    override fun containsValue(value: Nothing): Boolean = false
    override fun get(key: String): Nothing? = null
    override val entries: Set<Map.Entry<String, Nothing>> get() = throw UnsupportedOperationException()
    override val keys: Set<String> get() = throw UnsupportedOperationException()
    override val values: Collection<Nothing> get() = throw UnsupportedOperationException()
}

abstract class ThrowStringMapCase : Map<String, Nothing> {
    override fun get(key: String): Nothing = throw RuntimeException()
}

interface IAnyNullableMapCase : Map<Any?, Int> {
    override fun get(key: Any?): Int = 1
}

open class BaseCovariantMap : Map<Any, Number> {
    override val size: Int get() = 0
    override fun isEmpty(): Boolean = true
    override fun containsKey(key: Any): Boolean = false
    override fun containsValue(value: Number): Boolean = false
    override fun get(key: Any): Number? = null
    override val entries: Set<Map.Entry<Any, Number>> get() = emptySet()
    override val keys: Set<Any> get() = emptySet()
    override val values: Collection<Number> get() = emptyList()
}

class SubCovariantSame : BaseCovariantMap() {
    override fun get(key: Any): Number? = 1
}

class SubCovariantNarrow : BaseCovariantMap() {
    override fun get(key: Any): Int? = 2
}
"#;

#[test]
fn collection_bridge_special_flags_match_kotlinc_bytecode() {
    let report = common::classes_against_kotlinc_module(&[(
        "CollectionBridges.kt",
        COLLECTION_BRIDGES_SOURCE,
    )]);
    assert_eq!(report.differences(), Vec::<String>::new());
}
