fun <T> outer(outerValue: T): String {
    fun <S : T> forward(value: S): String = "$value"
    fun <R> echo(value: R, tag: String = "d"): String = "$value:$tag"
    return forward(outerValue) + echo(outerValue)
}

fun box(): String {
    val result = outer("k")
    return if (result == "kk:d") "OK" else result
}
