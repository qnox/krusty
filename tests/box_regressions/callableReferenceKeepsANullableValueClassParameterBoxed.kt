OPTIONAL_JVM_INLINE_ANNOTATION value class Wrapped(val value: Int)
var result: Int? = 0
object Target { fun accept(value: Wrapped?) { result = value?.value } }
fun box(): String {
Wrapped(42).let(Target::accept)
if (result != 42) return "value:$result"
null.let(Target::accept)
return if (result == null) "OK" else "null:$result"
}
