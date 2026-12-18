fun Int?.orZero(step: Int): Int = if (this == null) 0 else this + step
fun count(): Int = 2
fun boxed(n: Int): Int = n.orZero(count())
fun box(): String = if (boxed(10) == 12) "OK" else "F:${boxed(10)}"
