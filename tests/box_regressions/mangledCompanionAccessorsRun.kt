OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int) {
    companion object {
        val zero = Id(0)
        var current = Id(1)
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

class Holder {
    companion object {
        val one = Id(1)
        var name = Name("n")
    }
}

fun box(): String {
    Id.current = Id(2)
    Holder.name = Name("m")
    val ok = Id.zero.raw == 0 && Id.current.raw == 2 && Holder.one.raw == 1 &&
        Holder.name.text == "m"
    return if (ok) "OK" else "fail"
}
