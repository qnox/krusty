@file:Suppress("RESERVED_MEMBER_INSIDE_VALUE_CLASS")

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val data: Int) {
    override fun equals(other: Any?): Boolean =
        other is Z &&
                data % 256 == other.data % 256
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class T(val text: String) {
    override fun equals(other: Any?): Boolean {
        if (other !is T) return false
        return text.length == other.text.length
    }

    override fun hashCode(): Int = text.length
}

fun box(): String {
    if (Z(0) != Z(256)) return "Z"
    if (T("ab") != T("cd") || T("a") == T("ab")) return "T"
    return "OK"
}
