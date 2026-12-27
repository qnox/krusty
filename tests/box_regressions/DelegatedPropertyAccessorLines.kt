class Opt<T>(var v: T) {
    operator fun getValue(r: Any?, p: kotlin.reflect.KProperty<*>): T = v
    operator fun setValue(r: Any?, p: kotlin.reflect.KProperty<*>, value: T) {
        v = value
    }
}

fun <T> opt(
    a: String,
    b: String,
    c: T,
): Opt<T> = Opt(c)

fun <T : Any> Opt<T>.req(): Opt<T> = this

class Cmd {
    private val plain by opt("a", "b", "c")
    private val target by opt(
        "--target",
        "-t",
        "Target",
    ).req()
    private var count by
        opt("n", "m", 1)
            .req()
    var lazyOne by opt("x", "y", 5).req()

    fun run(): String {
        count += 1
        lazyOne = 7
        return plain + target + count + lazyOne
    }
}

fun box(): String {
    val got = Cmd().run()
    return if (got == "cTarget27") "OK" else "Fail: $got"
}
