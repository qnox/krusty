// A NON-vararg extension whose last parameter merely IS an array (`Array<out T>?.contentEquals(other:
// Array<out T>?)`) must pass its argument THROUGH. Keying the packing off the parameter shape instead
// of the callee's own `vararg` flag wrapped the caller's array in a fresh 1-element array, so two equal
// arrays compared unequal — a silent wrong ANSWER, not a crash.

fun box(): String {
val three: Array<Int> = arrayOf(1, 2, 3)
if (!three.contentEquals(arrayOf(1, 2, 3))) return "f1"
if (three.contentEquals(arrayOf(1, 2))) return "f2"
return "OK"
}
