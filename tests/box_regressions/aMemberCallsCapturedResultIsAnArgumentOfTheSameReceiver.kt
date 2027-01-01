abstract class Override<T> {
    abstract val current: T
    abstract fun make(): T
    abstract fun String.value(): T
    abstract fun isDefaultValue(value: T): Boolean
}

object Text : Override<String>() {
    override val current: String = "a"
    override fun make(): String = current
    override fun String.value(): String = this
    override fun isDefaultValue(value: String): Boolean = value == current
}

fun Override<*>.implicitReceiver(): Boolean = isDefaultValue(make()) && isDefaultValue("a".value())

fun Override<*>.explicitReceiver(): Boolean =
    this.isDefaultValue(this.make()) && isDefaultValue(this.make()) && this.isDefaultValue(make())

fun pick(): Override<*> = Text

fun box(): String {
    if (!pick().implicitReceiver()) return "implicit"
    if (!pick().explicitReceiver()) return "explicit"
    val inLambda = with(pick()) {
        val check = { text: String -> isDefaultValue(text.value()) }
        check("a")
    }
    return if (inLambda) "OK" else "lambda"
}
