// A dependency body that calls an override and leaves out an argument whose default the
// overridden declaration declares (`ensureCapacity()` with `required: Int = position + 1`) passes
// it through that declaration's default, on every lane: on Native and Wasm the body is lowered
// from the library's KLIB.
// MODULE: lib
abstract class Builder {
    abstract val position: Int

    abstract fun ensureCapacity(required: Int = position + 1)
}

class LongBuilder : Builder() {
    private var buffer = LongArray(1)
    override var position: Int = 0

    override fun ensureCapacity(required: Int) {
        if (buffer.size < required) buffer = buffer.copyOf(required * 2)
    }

    fun append(value: Long) {
        ensureCapacity()
        buffer[position++] = value
    }

    fun build(): LongArray = buffer.copyOf(position)
}

// MODULE: main(lib)
fun box(): String {
    val builder = LongBuilder()
    builder.append(1L)
    builder.append(2L)
    builder.append(3L)
    val built = builder.build().toList()
    return if (built == listOf(1L, 2L, 3L)) "OK" else built.toString()
}
