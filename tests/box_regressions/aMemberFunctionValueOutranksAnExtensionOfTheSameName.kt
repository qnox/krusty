class Holder(val run: (Int) -> Unit, val let: (String) -> String, val apply: (Int, Int) -> Int)

class Sink(val also: (String) -> Unit)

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
    return "OK"
}
