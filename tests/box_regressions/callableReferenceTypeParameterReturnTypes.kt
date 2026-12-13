// WITH_REFLECT
// TARGET_BACKEND: JVM_IR, NATIVE
// `KCallable.returnType` of a generic callable reference is the declared type, so it can name a type
// parameter: the classifier is a `KTypeParameter` owned by the declaration that declares it. Two
// type parameters are the same exactly when they are the same declaration's; a parameter of a class
// is the class's, shared by every member that names it. Kotlin/Wasm declares no `returnType`.
import kotlin.reflect.KFunction1
import kotlin.reflect.KFunction2
import kotlin.reflect.KProperty1
import kotlin.reflect.KTypeParameter

fun <T> ident(x: T): T = x
fun <T> other(x: T): T = x
fun <T : Number> bounded(x: T): T? = x

class Box<out E> {
    val stored: E? = null
    fun get(): E? = null
    fun <R> map(r: R): List<R> = listOf(r)
}

val <P> List<P>.firstOrNull2: P?
    get() = firstOrNull()

fun box(): String {
    val ident: KFunction1<Int, Int> = ::ident
    val identOnStrings: KFunction1<String, String> = ::ident
    val other: KFunction1<Int, Int> = ::other
    val bounded: KFunction1<Int, Int?> = ::bounded
    val result = ident.returnType
    if (result.isMarkedNullable) return "a declared T is not nullable"
    if (!bounded.returnType.isMarkedNullable) return "a declared T? is nullable"
    if (result.classifier !is KTypeParameter) return "the classifier of T is a type parameter"
    if (result.toString() != "T") return "T prints its name: $result"
    if (bounded.returnType.toString() != "T?") return "T? prints its name and mark: ${bounded.returnType}"
    if (result != identOnStrings.returnType) return "one declaration's T is one type"
    if (result.hashCode() != identOnStrings.returnType.hashCode()) return "one declaration's T hashes alike"
    if (result.classifier != identOnStrings.returnType.classifier) return "one declaration's T is one classifier"
    if (result == other.returnType) return "two declarations' T are different types"
    if (result.classifier == other.returnType.classifier) return "two declarations' T are different classifiers"
    if (result == bounded.returnType) return "T and T? are different types"

    val get: KFunction1<Box<String>, String?> = Box<String>::get
    val stored: KProperty1<Box<String>, String?> = Box<String>::stored
    val getOnInts: KFunction1<Box<Int>, Int?> = Box<Int>::get
    if (get.returnType != stored.returnType) return "a class's E is one type in each of its members"
    if (get.returnType != getOnInts.returnType) return "a class's E is one type for every instantiation"
    if (get.returnType.toString() != "E?") return "E? prints its name and mark: ${get.returnType}"
    if (get.returnType.classifier !is KTypeParameter) return "the classifier of E is a type parameter"

    val map: KFunction2<Box<String>, Int, List<Int>> = Box<String>::map
    if (map.returnType.toString() != "kotlin.collections.List<R>") return "a result naming R: ${map.returnType}"
    val first: KProperty1<List<Int>, Int?> = List<Int>::firstOrNull2
    if (first.returnType.toString() != "P?") return "P? prints its name and mark: ${first.returnType}"
    if (first.returnType.classifier !is KTypeParameter) return "the classifier of P is a type parameter"
    return "OK"
}
