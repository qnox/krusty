class Box<T>(val v: T) { fun show(): String = if (v == 1) "OK" else "fail" }
fun <R, T1> single(create: (T1) -> R, sample: R): R = sample
fun box(): String { val b = single(::Box, Box(1)); return b.show() }
