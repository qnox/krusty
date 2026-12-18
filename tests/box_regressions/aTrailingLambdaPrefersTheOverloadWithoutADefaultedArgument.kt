
fun app(block: () -> Unit): String { block(); return "OK" }
fun app(n: Int = 0, block: () -> Unit): Int { block(); return n }
fun viaExpressionBody() = app { }

class Builder { var label = "" }
fun build(block: suspend Builder.() -> Unit): String = "OK"
fun build(tag: String = "default", block: suspend Builder.() -> Unit): Int = tag.length
fun viaReceiverLambda() = build { label = "x" }

fun box(): String {
    val plain: String = viaExpressionBody()
    val receiver: String = viaReceiverLambda()
    return if (plain == "OK" && receiver == "OK") "OK" else "$plain $receiver"
}
