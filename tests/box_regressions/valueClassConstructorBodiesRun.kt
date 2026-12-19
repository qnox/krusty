var sink: Any? = null
var last = 0
var label = ""
OPTIONAL_JVM_INLINE_ANNOTATION value class Size(val x: Int) {
    constructor(s: String) : this(s.length) {
        sink = this
        class Local(val text: String) { init { label = text } }
        Local(s)
    }
    init {
        sink = this
        last = x
    }
}
fun box(): String {
    Size(3)
    if (sink != Size(3) || last != 3) return "fail primary"
    Size("abcd")
    if (sink != Size(4) || last != 4 || label != "abcd") return "fail secondary"
    return "OK"
}
