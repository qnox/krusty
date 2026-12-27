fun interface Greeting {
    fun greet(): String
}

fun interface Reader {
    fun Int.read(): String
}

val Int.label: String
    get() = "OK"

fun greeting(): () -> String = { "OK" }

val fromReference = Reader(Int::label)
val fromCall = Greeting(greeting())

fun wrap(function: () -> String): Greeting = Greeting(function)

fun box(): String {
    val read = with(fromReference) { 1.read() }
    if (read != "OK") return "fail: $read"
    if (fromCall.greet() != "OK") return "fail: ${fromCall.greet()}"
    return wrap(greeting()).greet()
}
