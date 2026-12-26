//! `@JvmSuppressWildcards` decides how a declaration's generic `Signature`s write declaration-site
//! variance: `true` writes it nowhere, `false` everywhere, redundant or not. The annotation of the
//! declaration wins over the containing ones; a property's reaches its backing field only; and
//! supertypes and type-parameter bounds keep their own mode. Moshi's reflection tests read the
//! wildcard back from a field's generic type.

use super::common;

const SOURCE: &str = r#"
open class Box<out T>
interface Sink<in T>

@JvmSuppressWildcards
class Suppressed<T : Comparable<Any>>(val m: List<Number>) : Box<Box<List<Number>>>() {
    var v: List<Number> = m
    fun <U : List<Number>> bounded(u: U): U = u
    fun all(x: (Number) -> Number, z: List<out Number>, w: Comparable<in Number>, o: List<out Any>) {}
    fun many(a: List<out String>, b: Sink<Box<Number>>, vararg c: Box<Number>) {}
    suspend fun later(x: List<String>): List<Number> = m
    @JvmSuppressWildcards(false) fun written(l: List<String>): List<String> = l
    class Nested(val l: List<Number>)
    companion object {
        @JvmStatic fun same(l: List<Number>): List<Number> = l
        @JvmField val shared: List<Number> = emptyList()
    }
}

@JvmSuppressWildcards(false)
class Written(l: List<String>, val m: List<String>) : Box<List<Int>>() {
    constructor() : this(emptyList(), emptyList())
    var v: List<String> = l
    lateinit var w: List<String>
    fun <T : Comparable<Any>> many(a: List<out String>, b: Sink<Any>, vararg c: Box<String>): Sink<Any>? = null
    fun all(x: (String) -> Int, y: Array<List<String>>, n: Map<in String, *>): (Int) -> String = TODO()
    suspend fun later(x: List<String>): List<String> = x
    @JvmSuppressWildcards fun plain(x: List<Number>): List<Number> = x
    class Nested {
        fun f(): List<String> = emptyList()
    }
    fun local(): Any = object {
        fun f(): List<String> = emptyList()
    }
    companion object {
        val c: List<String> = emptyList()
    }
}

class Own {
    @JvmSuppressWildcards(false) val p: List<String> = emptyList()
    @JvmSuppressWildcards var q: List<Number> = emptyList()
    @JvmSuppressWildcards(false) fun f(): List<String> = emptyList()
}

class Constructed(@JvmSuppressWildcards(false) val l: List<String>)

@JvmSuppressWildcards(false)
enum class Listed(val l: List<String>) { X(emptyList()) }

@JvmSuppressWildcards(false)
interface Declared {
    fun f(x: List<String>): List<String> = x
}

@JvmSuppressWildcards(false)
fun top(x: List<String>): List<String> = x

@JvmSuppressWildcards(false)
fun List<String>.extended(): List<String> = this

@JvmSuppressWildcards(false)
val topProperty: List<String> = emptyList()
"#;

#[test]
fn jvm_suppress_wildcards_shapes_generic_signatures_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[("Wildcards.kt", SOURCE)]);
    assert_eq!(
        classes.krusty.keys().collect::<Vec<_>>(),
        classes.reference.keys().collect::<Vec<_>>()
    );
    let differing = classes
        .reference
        .iter()
        .filter(|(class, reference)| classes.krusty[*class] != **reference)
        .map(|(class, _)| class)
        .collect::<Vec<_>>();
    assert!(differing.is_empty(), "differ from kotlinc: {differing:?}");
}
