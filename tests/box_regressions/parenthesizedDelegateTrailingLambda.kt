interface Greeter {
    fun greet(): String
}

fun lazyGreeter(make: () -> Greeter): Greeter = make()

object Real : Greeter {
    override fun greet(): String = "OK"
}

interface Holder {
    companion object Default : Greeter by (lazyGreeter {
        Real
    }) {
        fun twice(): String = greet() + greet()
    }
}

fun box(): String = if (Holder.twice() == "OKOK") Holder.greet() else "fail"
