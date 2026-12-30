// A method's result through a star-projected receiver keeps the capture while it is an argument,
// so another member of the same receiver accepts it.
abstract class Setting<T> {
    abstract val current: T

    fun isDefault(value: T): Boolean = value == current

    fun read(): T = current

    fun String.value(): T = current
}

object Flag : Setting<Boolean>() {
    override val current: Boolean = true
}

fun box(): String {
    val held: Setting<*> = Flag
    if (!held.isDefault(held.read())) return "explicit"
    val inside = with(held) {
        val check = { s: String -> isDefault(s.value()) }
        check("a") && isDefault(read()) && isDefault(this.read()) && isDefault("b".value())
    }
    return if (inside) "OK" else "implicit"
}
