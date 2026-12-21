@file:OptIn(ExperimentalUnsignedTypes::class)

import kotlin.jvm.JvmInline

OPTIONAL_JVM_INLINE_ANNOTATION
value class W(val a: UIntArray)
fun box(): String {
    val u = uintArrayOf(1u, 2u)
    val w = W(u)
    val rendered = "a" + ";" +
        u.size + ";" +
        "$u" + ";" +
        "$w" +
        ";z"
    return if (rendered == "a;2;UIntArray(storage=[1, 2]);W(a=UIntArray(storage=[1, 2]));z") "OK" else rendered
}
