interface Greeter {
    fun greet(): String
}

fun lazyGreeter(make: () -> Greeter): Greeter = make()

object Real : Greeter {
    override fun greet(): String = "OK"
}

class Holder : Greeter by (lazyGreeter {
    Real
}) {
    fun twice(): String = greet() + greet()
}

interface Registry {
    companion object Default : Greeter by (lazyGreeter {
        Real
    }) {
        fun twice(): String = greet() + greet()
    }
}

fun box(): String {
    if (Holder().twice() != "OKOK") return "fail class"
    if (Registry.twice() != "OKOK") return "fail companion"
    return Holder().greet()
}
