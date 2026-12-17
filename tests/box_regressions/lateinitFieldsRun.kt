open class Holder {
lateinit var open: String
internal lateinit var module: String
protected lateinit var family: String
private lateinit var hidden: String
lateinit var guarded: String
private set
lateinit var exposed: String
protected set
internal lateinit var shared: String
private set
protected var calculated: String = ""
get() = field
set(value) { field = value }
var plain: String = ""
fun fill() { guarded = "g"; hidden = "h"; family = "f"; shared = "s" }
fun hiddenValue(): String = hidden
inner class Probe : Holder() {
fun read(): String {
open = "o"; module = "m"; exposed = "x"; calculated = "c"; fill()
return open + module + family + guarded + hiddenValue() + exposed + shared + calculated
}
}
}
object Registry {
lateinit var entry: String
lateinit var locked: String
private set
internal lateinit var kept: String
private set
fun lock() { locked = "l"; kept = "k" }
}
fun box(): String {
Registry.entry = "e"
Registry.lock()
val read = Holder().Probe().read() + Registry.entry + Registry.locked + Registry.kept
return if (read == "omfghxscelk") "OK" else "fail: " + read
}
