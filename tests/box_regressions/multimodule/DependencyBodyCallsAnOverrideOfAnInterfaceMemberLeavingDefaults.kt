// A dependency body that calls an override and leaves out arguments whose defaults an interface
// declares (`buffer.write(bytes)` with `endIndex: Int = source.size`) runs the interface member's
// default entry on every lane, whether the receiver is typed by the override or by the interface:
// on Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
interface Sink {
    fun write(source: ByteArray, startIndex: Int = 0, endIndex: Int = source.size): Int
}

class Buffer : Sink {
    var total = 0
    override fun write(source: ByteArray, startIndex: Int, endIndex: Int): Int {
        total += endIndex - startIndex
        return total
    }
}

fun fill(buffer: Buffer, bytes: ByteArray): Int {
    buffer.write(bytes)
    return buffer.write(bytes, 1)
}

fun drain(sink: Sink, bytes: ByteArray): Int {
    sink.write(bytes, 2)
    return sink.write(bytes)
}

// MODULE: main(lib)
fun box(): String {
    val filled = fill(Buffer(), ByteArray(5))
    if (filled != 9) return "FAIL fill $filled"
    val drained = drain(Buffer(), ByteArray(5))
    if (drained != 8) return "FAIL drain $drained"
    return "OK"
}
