// Calls from both producers dispatch through Root after the anonymous object escapes.
// MODULE: lib
// FILE: Producer.kt
package fixture.lexicaloverridepaths

interface Root<T> {
    fun first(): T
    val carried: T
}

interface OverrideBranch<T> : Root<T> {
    override fun first(): T
    override val carried: T
}

interface OtherBranch<T> : Root<T>

interface Join<T> : OverrideBranch<T>, OtherBranch<T>

@Suppress("NOTHING_TO_INLINE")
inline fun throughInline(value: String): Root<String> = object : Join<String> {
    override fun first(): String = "inline:" + value
    override val carried: String
        get() = "carry:" + value
}

class Box(private val value: String) {
    val result: Root<String>
        get() = object : Join<String> {
            override fun first(): String = "ordinary:" + value
            override val carried: String
                get() = "carry:" + value
        }
}

// MODULE: main(lib)
// FILE: Consumer.kt
import fixture.lexicaloverridepaths.Box
import fixture.lexicaloverridepaths.Root
import fixture.lexicaloverridepaths.throughInline

private fun assertRoot(value: Root<String>, function: String, getter: String) {
    check(value.first() == function)
    check(value.carried == getter)
}

fun box(): String {
    val first = throughInline("left")
    val second = throughInline("right")
    assertRoot(second, "inline:right", "carry:right")
    assertRoot(first, "inline:left", "carry:left")
    val earlier = Box("one").result
    val later = Box("two").result
    assertRoot(later, "ordinary:two", "carry:two")
    assertRoot(earlier, "ordinary:one", "carry:one")
    return "OK"
}
