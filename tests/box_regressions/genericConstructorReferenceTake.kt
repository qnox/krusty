class Box<T>(val v: T) { fun show(): String = if (v == 1) "OK" else "fail" }
fun <R, T1> take(create: (T1) -> R, arg: T1): R = create(arg)
fun box(): String { val b = take(::Box, 1); return b.show() }
