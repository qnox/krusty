// KOTLINC_VERSION: [2.5.0,)
// LANGUAGE: +FullValueClasses
// A full value class stores its constructor properties before `super(…)` only when it extends an
// abstract value class, whose `init` block may read them; one that extends `Any` calls `super()`
// first.

var log = ""

abstract value class Shape {
    abstract val name: String
    init { log += "Shape(" + describe() + ");" }
    open fun describe(): String = name
}

value class Square(override val name: String, val side: Int) : Shape() {
    init { log += "Square($name,$side);" }
    override fun describe(): String = "square $name of $side"
}

value class Point(val x: Int, val y: Int?) {
    init { log += "Point($x,$y);" }
}

fun box(): String {
    val s = Square("a", 2)
    val p = Point(1, null)
    if (s.side != 2 || p.x != 1 || p.y != null) return "fail: fields"
    if (log != "Shape(square a of 2);Square(a,2);Point(1,null);") return "fail: $log"
    return "OK"
}
