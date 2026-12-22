OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

interface Parser {
    fun rep(n: Count): String = if (n.value == 1) "rep1" else "rep?"
}

interface ByteParser : Parser

class Concrete : ByteParser

fun box(): String = if (Concrete().rep(Count(1)) == "rep1") "OK" else "fail"
