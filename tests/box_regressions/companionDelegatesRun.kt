OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int) {
    companion object {
        val label by lazy { "one" }
    }
}

class Holder {
    companion object {
        val lazyTwo by lazy { "two" }
    }
}

fun box(): String = if (Id.label == "one" && Holder.lazyTwo == "two") "OK" else "fail"
