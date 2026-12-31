// JVM_TARGET: 11
@JvmInline
value class Name(val text: String)

fun <T : UInt> number(value: T) = "n$value"
fun <T : Name> name(value: T) = "n$value"
fun <T : Name?> nullable(value: T) = "n$value"
fun <T : Name> alone(value: T) = "$value"

fun box() = number(UInt.MAX_VALUE) + " " + name(Name("a")) + " " + nullable(Name("b")) + " " +
    nullable<Name?>(null) + " " + alone(Name("c"))
