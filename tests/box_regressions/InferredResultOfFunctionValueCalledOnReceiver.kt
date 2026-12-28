val topSuffix: String.() -> String = { this + "K" }

val fromTop = "O".topSuffix()

fun nullable(value: String?): String? = value

val fromTopSafe = nullable("O")?.topSuffix()

class Holder {
    val suffix: String.() -> String = { this + "K" }
    val joined: String.(String) -> String = { this + it }

    val fromMember = "O".suffix()
    fun expressionBody() = "O".suffix()
    fun withArgument() = "O".joined("K")
    fun safe() = nullable("O")?.joined("K")

    private val nested = object {
        fun result() = "O".suffix()
    }

    fun fromNested() = nested.result()
}

fun box(): String {
    val holder = Holder()
    val results = listOf(
        fromTop,
        fromTopSafe,
        holder.fromMember,
        holder.expressionBody(),
        holder.withArgument(),
        holder.safe(),
        holder.fromNested(),
    )
    return if (results.all { it == "OK" }) "OK" else results.toString()
}
