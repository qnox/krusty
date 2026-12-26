// WITH_STDLIB
OPTIONAL_JVM_INLINE_ANNOTATION
value class Amount(val value: Double)

interface Decoder<FROM, TO> {
    fun decode(source: FROM): TO
}

class StringToAmount : Decoder<String, Amount> {
    override fun decode(source: String) = Amount(source.toDouble())
}

fun box(): String {
    val decoder = StringToAmount()
    val amount = decoder.decode("2019")
    if (amount.value != 2019.0) return "decode: $amount"
    val viaReference = "7".let(decoder::decode)
    if (viaReference.value != 7.0) return "reference: $viaReference"
    return "OK"
}
