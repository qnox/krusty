// WITH_STDLIB

class Opt<T>(val value: T) {
    operator fun provideDelegate(thisRef: Any?, property: Any?): Opt<T> = this
    operator fun getValue(thisRef: Any?, property: Any?): T = value
}

fun option(vararg names: String, help: String = ""): Opt<String?> = Opt(null)

fun Opt<String?>.required(): Opt<String> = Opt("x")

fun Opt<String?>.flag(): Opt<Boolean> = Opt(false)

class Command {
    private val local by option("--local", help = "Use local engine").flag()
    private val configFile by option("--config", "-c", help = "Path to the config file")
    private val target by option(
        "--target",
        "-t",
        help = "Target to destroy",
    ).required()
    private val chained by
        option("a")
            .required()
    private val broken by option("c")
        .required()

    fun describe() = "$local $configFile $target $chained $broken"
}

fun box(): String = if (Command().describe() == "false null x x x") "OK" else "fail"
