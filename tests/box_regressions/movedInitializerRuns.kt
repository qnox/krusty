OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int)

class Holder {
    companion object {
        var counter = 0
        val zero = Id(0)
        init {
            counter += 1
        }
    }
}

fun box(): String = if (Holder.zero.raw == 0 && Holder.counter == 1) "OK" else "fail"
