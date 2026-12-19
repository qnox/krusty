OPTIONAL_JVM_INLINE_ANNOTATION
value class IC(val x: Int) {
    fun Int.memberExt(y: IC): Int = this + y.x + x
}

class Holder {
    fun IC.ext(): Int = x
    fun String.ext2(y: IC): Int = y.x + length
}

fun IC.top(): Int = x
fun String.top2(y: IC): Int = y.x + length
internal fun IC.internalTop(): Int = x
val IC.prop: Int get() = x

fun box(): String {
    val ic = IC(1)
    val sum = with(ic) { 2.memberExt(ic) } + with(Holder()) { ic.ext() + "s".ext2(ic) } +
        ic.top() + "x".top2(ic) + ic.internalTop() + ic.prop
    return if (sum == 12) "OK" else "fail $sum"
}
