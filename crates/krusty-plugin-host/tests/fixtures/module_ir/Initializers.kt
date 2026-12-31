package initializers

fun twice(x: Int): Int = x * 2

val inferred = 3

private val hidden: String? = null

internal var computed = twice(2)

class Holder {
    private val secret = "s"
    internal var doubled: Int = twice(3)
}

object Registry {
    val name: String = "registry"
}
