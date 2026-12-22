// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count<T>(val n: Int)
OPTIONAL_JVM_INLINE_ANNOTATION
value class Text<T>(val s: String)
OPTIONAL_JVM_INLINE_ANNOTATION
value class Maybe<T>(val value: T?)
var valueCalls = 0
fun <T> directCount(): Count<T> { valueCalls++; return Count(7) }
fun <T> directText(): Text<T> { valueCalls++; return Text("OK") }
fun <T> directMaybe(): Maybe<T> { valueCalls++; return Maybe(null) }
fun <T> through(value: T): T { valueCalls++; return value }
fun countCarrier(): Int = directCount<String>()!!.n
fun countBox(): Int = through<Count<String>?>(Count(11))!!.n
fun textCarrier(): String = directText<String>()!!.s
fun textBox(): String = through<Text<String>?>(Text("OK"))!!.s
fun maybeCarrier(): String? = directMaybe<String>().value
fun maybeBox(): String? = through<Maybe<String>?>(Maybe(null))!!.value
fun propertyInt(value: Maybe<Int>): Int = value.value!!
fun propertyText(value: Maybe<String>): String = value.value!!
fun box(): String {
    if (countCarrier() != 7 || countBox() != 11) return "count"
    if (textCarrier() != "OK" || textBox() != "OK") return "text"
    if (maybeCarrier() != null || maybeBox() != null) return "payload"
    if (propertyInt(Maybe(13)) != 13 || propertyText(Maybe("OK")) != "OK") return "property"
    try {
        through<Maybe<String>?>(null)!!
        return "null box"
    } catch (error: NullPointerException) {}
    return if (valueCalls == 7) "OK" else "evaluation"
}
