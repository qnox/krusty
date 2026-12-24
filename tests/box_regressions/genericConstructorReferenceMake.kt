class Box<T>(val v: T)
fun <R> make(create: (Int) -> R): R = create(1)
fun box(): String { val b = make(::Box); return if (b.v == 1) "OK" else "fail" }
