interface Greeter {
    fun greet(): String
}

fun makeGreeter(): Greeter = Real

object Real : Greeter {
    override fun greet(): String = "OK"
}

object Named : Greeter by makeGreeter() {
    val suffix = "!"

    fun twice(): String = greet() + greet() + suffix
}

interface Holder {
    companion object Default : Greeter by makeGreeter() {
        fun twice(): String = greet() + greet()
    }
}

fun box(): String {
    if (Named.twice() != "OKOK!") return "fail named"
    if (Holder.twice() != "OKOK") return "fail companion"
    return Named.greet()
}
