// WITH_STDLIB

class Outer {
    annotation class Inner(val v: Int)
}

annotation class Plain

fun box(): String {
    if (Outer.Inner(1).toString() != "@Outer.Inner(v=1)") return Outer.Inner(1).toString()
    if (Plain().toString() != "@Plain()") return Plain().toString()
    return "OK"
}
