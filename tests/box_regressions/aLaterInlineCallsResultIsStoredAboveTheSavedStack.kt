// WITH_STDLIB
// Each inline call after the first is made with the earlier result on the operand stack. The stack
// is saved above the locals of the inline calls that already finished, so the later call's result is
// stored above that saved word and not in a slot an earlier call has left free.
fun measured(w: String): Int = w.let { it.length } + w.run { length } + with(w) { length }

fun box(): String {
    val result = measured("abc")
    return if (result == 9) "OK" else "FAIL: $result"
}
