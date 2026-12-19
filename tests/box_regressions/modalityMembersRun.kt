import kotlin.reflect.KProperty
interface Gauge { fun read(): Int; fun scale(): Int = 1 }
open class Meter : Gauge {
override fun read(): Int = 1
final override fun scale(): Int = 2
fun plain(): Int = 3
open fun tuned(): Int = 4
private fun hidden(): Int = 5
val fixed: Int = 6
open val loose: Int = 7
}
class Dial : Meter() {
override fun tuned(): Int = 8
override val loose: Int = 9
open fun spare(): Int = 10
}
abstract class Probe { abstract fun sample(): Int; fun steady(): Int = 11 }
open class Relay(val inner: Gauge) : Gauge by inner
class Sealed(val inner: Gauge) : Gauge by inner
interface Level { val depth: Int }
class Cell { operator fun getValue(owner: Any?, property: KProperty<*>): Int = 15 }
class Shaft : Level { override val depth: Int by Cell() }
enum class Mode { SLOW { override fun rate(): Int = 12 }; open fun rate(): Int = 13; fun base(): Int = 14 }
fun box(): String {
val dial = Dial()
val total = dial.read() + dial.scale() + dial.plain() + dial.tuned() + dial.fixed + dial.loose + dial.spare() + Mode.SLOW.rate() + Shaft().depth
return if (total == 66) "OK" else "fail: " + total
}
