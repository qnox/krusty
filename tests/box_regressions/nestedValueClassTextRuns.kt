class C {
    OPTIONAL_JVM_INLINE_ANNOTATION
    value class IC1(val s: String)

    companion object {
        OPTIONAL_JVM_INLINE_ANNOTATION
        value class IC2(val s: String)
    }
}

object O {
    OPTIONAL_JVM_INLINE_ANNOTATION
    value class IC3(val s: String)
}

fun box(): String {
    val text = "${C.IC1("a")}${C.Companion.IC2("b")}${O.IC3("c")}"
    return if (text == "IC1(s=a)IC2(s=b)IC3(s=c)") "OK" else text
}
