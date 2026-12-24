fun interface Base<T> {
    fun accept(value: T)
}

fun interface Sub<T> : Base<T> {
    fun consume(value: T)
    override fun accept(value: T) = consume(value)
}

fun box(): String {
    var namedSeen = ""
    var implicitSeen = ""
    val named = Sub<String> { value -> namedSeen = value }
    val implicit = Sub<String> { implicitSeen = it }
    val omitted = Sub<String> { }
    named.accept("O")
    implicit.consume("K")
    omitted.accept("")
    return namedSeen + implicitSeen
}
