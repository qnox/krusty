interface Slot<T> {
var stored: T
val count: T
}
class Box(var inner: String) : Slot<String> {
override var stored: String
get() = inner
set(value) { inner = value }
override val count: String get() = inner.length.toString()
}
class Crate(slot: Slot<String>) : Slot<String> by slot
interface Gauge<T> { val level: T }
class Meter(gauge: Gauge<Int>) : Gauge<Int> by gauge
fun box(): String {
val crate: Slot<String> = Crate(Box("fail"))
crate.stored = "OK"
val meter: Gauge<Int> = Meter(object : Gauge<Int> { override val level = 2 })
if (crate.count != "2" || meter.level != 2) return "fail: " + crate.count
return crate.stored
}
