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

// Without `provideDelegate` the store stays on the line the delegate's last call is on; only the
// accessors' convention calls are at the line the expression starts.
class Plain<T>(val value: T) {
    operator fun getValue(thisRef: Any?, property: Any?): T = value
}

fun plain(vararg names: String): Plain<String?> = Plain(null)

fun Plain<String?>.needed(): Plain<String> = Plain("p")

class PlainCommand {
    private val target by plain(
        "--target",
        "-t",
    ).needed()
    private val chained by
        plain("a")
            .needed()
    private val broken by plain("c")
        .needed()

    fun describe() = "$target $chained $broken"
}

fun box(): String = if (Command().describe() == "false null x x x" && PlainCommand().describe() == "p p p") "OK" else "fail"
