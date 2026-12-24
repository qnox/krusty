class Box<T>(val v: T)
fun make(create: (Int) -> Box<Int>): Box<Int> = create(1)
fun box(): String { val b = make(::Box); return if (b.v == 1) "OK" else "fail" }
