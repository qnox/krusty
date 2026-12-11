// WITH_STDLIB
// MODULE: library
// FILE: Library.kt
package fixture

import kotlin.reflect.KFunction1
import kotlin.reflect.KFunction2

class Segment<E>(val id: Long, val prev: Segment<E>?)

// No provider records a function private to its file: the library's own bodies reference it, as
// a channel references its segment factory.
private fun <E> createSegment(id: Long, prev: Segment<E>?): Segment<E> = Segment(id, prev)

private fun twice(value: Int): Int = value * 2

fun <E> segmentFactory(): KFunction2<Long, Segment<E>?, Segment<E>> = ::createSegment

fun doubler(): KFunction1<Int, Int> = ::twice


// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val factory = segmentFactory<String>()
    val first = factory(1L, null)
    val second = factory(2L, first)
    if (second.id != 2L || second.prev !== first || first.prev != null) return "segments"
    if (factory.name != "createSegment") return "segment name: ${factory.name}"
    val double = doubler()
    if (double(21) != 42 || double.name != "twice") return "private: ${double.name}"
    return "OK"
}
