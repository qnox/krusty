inline fun <reified T : Any> functionReturnedByEscapingLambda(suffix: String): () -> (String) -> String =
    { { prefix -> prefix + T::class.simpleName + suffix } }

fun box(): String {
    val closing = functionReturnedByEscapingLambda<Long>("!")()("a")
    if (closing != "aLong!") return "fail closing: $closing"
    return "OK"
}
