class Slot<T : Any>(val held: T?)
OPTIONAL_JVM_INLINE_ANNOTATION value class Count(val n: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class Text(val string: String)
fun count(x: Count?) = Slot(x)
fun text(x: Text?) = Slot(x)
fun readCount(s: Slot<Count>): Count? = s.held
fun readText(s: Slot<Text>): Text? = s.held
fun box(): String {
    if (readCount(count(null)) != null || readText(text(null)) != null) return "fail null"
    if (readCount(count(Count(1)))?.n != 1) return "fail count"
    return if (readText(text(Text("a")))?.string == "a") "OK" else "fail text"
}
