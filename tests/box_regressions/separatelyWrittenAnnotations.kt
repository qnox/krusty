// WITH_STDLIB

annotation class Once

@Once
class Marked

@Once
fun first(@Once x: Int, @Once y: Int) = x + y

@Once
fun second() = first(0, 0)

class Holder(@param:Once val a: Int) {
    @Once
    @get:Once
    var b: Int = a
}

fun box(): String = if (second() + Holder(0).b == 0) "OK" else "fail"
