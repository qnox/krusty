OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val raw: Int) {
    companion object {
        val x by lazy { Id(1) }
        val label by lazy { "one" }
    }
}

class Holder {
    companion object {
        val y by lazy { Id(2) }
        val lazyTwo by lazy { "two" }
    }
}

fun box(): String =
    if (Id.x.raw == 1 && Holder.y.raw == 2 && Id.label == "one" && Holder.lazyTwo == "two") "OK"
    else "fail"
