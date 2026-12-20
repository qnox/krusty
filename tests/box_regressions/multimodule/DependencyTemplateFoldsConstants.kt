// A library body's string template holds constants of other types than `String` (kotlinx-io's
// `Buffer.writableSegment`: `"... [1, ${Segment.SIZE}]"` with a `const val` of type `Int`): on Native
// and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
class Segment {
    companion object {
        const val SIZE = 8192
        const val LIMITED = true
        const val STEP = 3L
        const val MASK: UInt = 4294967295u
    }
}

class Buffer {
    fun writableSegment(minimumCapacity: Int): Int {
        require(minimumCapacity >= 1 && minimumCapacity <= Segment.SIZE) {
            "unexpected capacity ($minimumCapacity), should be in range [1, ${Segment.SIZE}] " +
                "limited=${Segment.LIMITED} step=${Segment.STEP} mask=${Segment.MASK}"
        }
        return minimumCapacity
    }
}

// MODULE: main(lib)
fun box(): String {
    val buffer = Buffer()
    if (buffer.writableSegment(5) != 5) return "fail"
    val message = try {
        buffer.writableSegment(0)
        return "no failure"
    } catch (e: IllegalArgumentException) {
        e.message
    }
    val expected = "unexpected capacity (0), should be in range [1, 8192] limited=true step=3 mask=4294967295"
    return if (message == expected) "OK" else "$message"
}
