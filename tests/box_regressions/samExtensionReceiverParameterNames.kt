OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val text: String)

fun interface IntExtSam {
    fun Int.accept(s: String): String
}

fun interface StringPrintSam {
    fun String.print(): String
}

fun interface SuperIntExtSam {
    fun Int.wide(s: String): String
}

fun interface TagExtSam {
    fun Tag.format(s: String): String
}

fun Int.intExt(s: String): String = "$this$s"
fun intPlain(a: Int, s: String): String = "$a$s"
fun stringEcho(a: String): String = a
fun Number.numberExt(s: String): String = "${toInt()}$s"
fun numberPlain(n: Number, s: String): String = "${n.toInt()}$s"
fun tagFormat(t: Tag, s: String): String = "${t.text}$s"

class PrintDelegate(delegate: StringPrintSam) : StringPrintSam by delegate

val intRefExt = IntExtSam(Int::intExt)
val intRefPlain = IntExtSam(::intPlain)
val superRefExt = SuperIntExtSam(Number::numberExt)
val superRefPlain = SuperIntExtSam(::numberPlain)
val tagRef = TagExtSam(::tagFormat)

fun box(): String {
    var r = ""
    with(intRefExt) { r += 1.accept("a") }
    with(intRefPlain) { r += 2.accept("b") }
    if (r != "1a2b") return "fail-int:$r"

    val delegated = PrintDelegate(StringPrintSam(::stringEcho))
    with(delegated) {
        if ("hi".print() != "hi") return "fail-delegated"
    }

    var w = ""
    with(superRefExt) { w += 3.wide("c") }
    with(superRefPlain) { w += 4.wide("d") }
    if (w != "3c4d") return "fail-super:$w"

    with(tagRef) {
        if (Tag("O").format("K") != "OK") return "fail-tag"
    }
    return "OK"
}
