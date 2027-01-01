// `apply` and `also` on a value class return the receiver they saved, whatever the carrier is and
// whether the result stays unboxed or is boxed on the way out.
var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

fun applied(raw: Int): Count = Count(raw).apply { log += "p$raw;" }

fun alsoed(raw: Int): Count = Count(raw).also { log += "s${it.raw};" }

fun labelled(text: String): Label = Label(text).apply { log += "l$text;" }

fun boxed(raw: Int): Any = Count(raw).apply { log += "b$raw;" }

fun box(): String {
    if (applied(1).raw != 1) return "apply: $log"
    if (alsoed(2).raw != 2) return "also: $log"
    if (labelled("a").text != "a") return "reference carrier: $log"
    if (boxed(3) != Count(3)) return "boxed: $log"
    return if (log == "p1;s2;la;b3;") "OK" else "log: $log"
}
