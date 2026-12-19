OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val x: String)

val Z.xx: Int get() = x
var S.text: String
    get() = x
    set(value) {}

fun box(): String {
    S("a").text = "b"
    return if (Z(1).xx == 1 && S("OK").text == "OK") "OK" else "fail"
}
