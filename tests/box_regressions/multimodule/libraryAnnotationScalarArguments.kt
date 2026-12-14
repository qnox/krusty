// A library whose annotation applications state byte, short, float and primitive-array arguments,
// read by a program linked against its KLIB.
// MODULE: lib
// FILE: Marks.kt
package fixture

@Target(AnnotationTarget.FUNCTION, AnnotationTarget.PROPERTY, AnnotationTarget.CLASS)
@Retention(AnnotationRetention.RUNTIME)
annotation class Scalars(
    val byte: Byte,
    val short: Short,
    val float: Float,
    val ints: IntArray,
    val longs: LongArray,
    val chars: CharArray,
    val bools: BooleanArray,
    val floats: FloatArray,
)

@Target(AnnotationTarget.FUNCTION)
annotation class Defaults(
    val ints: IntArray = [],
    val names: Array<String> = ["a", "b"],
    val floats: FloatArray = [1.5f],
)

@Defaults
fun defaulted(): String = "defaulted"

@Scalars(byte = 1, short = 2, float = 0.5f, ints = [3, 4], longs = [], chars = ['a'], bools = [true], floats = [1.5f])
fun marked(): String = "marked"

@Scalars(byte = -1, short = 300, float = 2.0f, ints = [], longs = [5L], chars = ['b', 'c'], bools = [false, true], floats = [0.25f, 4.0f])
class Holder(@Scalars(byte = 7, short = 8, float = 9.0f, ints = [10], longs = [], chars = [], bools = [], floats = []) val size: Int)

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (marked() != "marked") return "marked"
    if (defaulted() != "defaulted") return "defaulted"
    if (Holder(2).size != 2) return "size"
    return "OK"
}
