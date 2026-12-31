// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: a `null` put in through an unchecked cast, so what fails is the platform's
// own. The JVM check throws a NullPointerException, Wasm casts the element first and throws a
// ClassCastException, and kotlinc's Native binary crashes.
// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val s: String)
OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val i: Int)
OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val s: String?)

fun ref(list: List<V>) { list[0]!! }
fun int(list: List<I>) { list[0]!! }
fun nullable(list: List<N>) { list[0]!! }

@Suppress("UNCHECKED_CAST")
fun box(): String {
    val missing: List<Any?> = listOf<Any?>(null)
    var thrown = 0
    try { ref(missing as List<V>) } catch (e: NullPointerException) { thrown++ }
    try { int(missing as List<I>) } catch (e: NullPointerException) { thrown++ }
    try { nullable(missing as List<N>) } catch (e: NullPointerException) { thrown++ }
    return if (thrown == 3) "OK" else "fail: $thrown of 3"
}
