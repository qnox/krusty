class Holder(val run: (Int) -> Unit, val let: (String) -> String, val apply: (Int, Int) -> Int)

class Sink(val also: (String) -> Unit)

class Tagged(val tag: String, val run: (Int) -> String)

class Taker(val run: (Taker.() -> String) -> String)

fun box(): String {
    val holder = Holder({ }, { it + "!" }, { a, b -> a + b })
    var seen = 0
    val recorder = Holder({ seen += it }, { it }, { a, _ -> a })
    recorder.run(5)
    holder.run(1)
    if (seen != 5) return "Fail run: $seen"
    if (holder.let("a") != "a!") return "Fail let"
    if (holder.apply(2, 3) != 5) return "Fail apply"
    val collected = StringBuilder()
    val sink = Sink { collected.append(it) }
    sink.also("x")
    if (collected.toString() != "x") return "Fail also: $collected"
    // A lambda argument keeps kotlinc's choice of the standard library extension, whose receiver
    // the lambda sees; a function value argument both candidates accept goes to the member.
    val tagged = Tagged("t") { "member$it" }
    if (tagged.run { tag + 1 } != "t1") return "Fail lambda"
    val body: Taker.() -> String = { "arg" }
    if (Taker { "member" }.run(body) != "member") return "Fail value argument"
    return boxExtensionPropertyBesideFunction()
}

class Plain

val Plain.pick: (Int) -> String get() = { "property" }

fun Plain.pick(x: Int): String = "function"

fun boxExtensionPropertyBesideFunction(): String =
    if (Plain().pick(1) == "function") "OK" else "Fail: an extension function precedes an extension property's invoke"
