interface Shape {
    fun name(): String
}

class Circle(val label: String) : Shape {
    override fun name() = label
}

fun named(labels: List<String>): List<Shape> = labels.map { Circle(it) }

fun assigned(labels: List<String>): List<Shape> {
    val result: List<Shape> = labels.map { Circle(it) }
    return result
}

fun mapped(labels: Set<String>): Set<Shape> = labels.mapTo(mutableSetOf()) { Circle(it) }

fun box(): String {
    val a = named(listOf("a", "b")).joinToString { it.name() }
    val b = assigned(listOf("c")).joinToString { it.name() }
    val c = mapped(setOf("d")).joinToString { it.name() }
    return if (a == "a, b" && b == "c" && c == "d") "OK" else "Fail $a $b $c"
}
