package defaults

fun scaled(n: Int = 1, factor: Int = n * 2): Int = n * factor

fun greeted(name: String, greeting: String = "hello $name"): String = greeting

fun pick(first: Boolean, value: Int = if (first) 1 else 2): Int = value

class Sized(val width: Int = 4, height: Int = width + 1) {
    val area: Int = width * height

    fun grown(by: Int = width, label: String = "x$by"): String = label + by
}

interface Named {
    fun name(prefix: String = "n"): String
}

abstract class Shape(private val sides: Int = 3) {
    abstract fun draw(scale: Int = sides): Int
}

object Registry {
    fun register(key: String = "default", count: Int = key.length): Int = count
}
