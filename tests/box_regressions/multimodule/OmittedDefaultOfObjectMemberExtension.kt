// A member extension of a companion object with a declared default, called from another module
// through an import with the default left out, runs the declaration's default-argument entry
// (okio's `ByteArray.toByteString()`): the member is final, so it is no slot of its class, and its
// entry reaches it directly.
// MODULE: lib
class Holder(val count: Int)

class Box {
    companion object {
        fun ByteArray.holder(offset: Int = 0, count: Int = size - offset): Holder =
            Holder(if (isEmpty()) -1 else count)
    }
}

object Single {
    fun ByteArray.holder(offset: Int = 0, count: Int = size - offset): Holder =
        Holder(if (isEmpty()) -1 else count)
}

// MODULE: main(lib)
import Box.Companion.holder
import Single.holder as singleHolder

fun box(): String {
    val bytes = byteArrayOf(1, 2, 3)
    val whole = bytes.holder().count
    val tail = bytes.holder(1).count
    val single = bytes.singleHolder().count
    return if (whole == 3 && tail == 2 && single == 3) "OK" else "fail: $whole $tail $single"
}
