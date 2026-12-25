// WITH_STDLIB
interface Sink { fun accept(value: Throwable?) }
fun captured(block: (Throwable) -> Unit): Sink = object : Sink {
override fun accept(value: Throwable?) { value?.let(block) }
}
fun box(): String {
var result = "FAIL"
captured { result = it.message!! }.accept(RuntimeException("OK"))
return result
}
