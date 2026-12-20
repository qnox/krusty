fun <T> outer(outerValue: T): String {
    fun <S : T> forward(value: S): String = "$value"
    fun <R> echo(value: R, tag: String = "d"): String = "$value:$tag"
    fun <S> pick(first: S, second: S): S = first
    val joined: Any? = pick(outerValue, 1)
    return forward(outerValue) + echo(outerValue) + joined
}

fun box(): String {
    val result = outer("k")
    return if (result == "kk:dk") "OK" else result
}
