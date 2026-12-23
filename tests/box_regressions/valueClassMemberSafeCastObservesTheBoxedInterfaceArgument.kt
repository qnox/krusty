interface Marker
var sink: Any? = null
OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val value: Int) : Marker {
fun save(other: Marker) { sink = (other as? Wrapped)?.value }
}
fun box(): String {
val value = Wrapped(5)
value.save(value)
return if (sink == 5) "OK" else "Fail:$sink"
}
