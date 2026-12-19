// WITH_STDLIB
var result = "fail"
fun consumeUnit(block: () -> Unit) { block() }
fun box(): String {
consumeUnit { when (2) { 2 -> { result = "OK"; 42 } } }
return result
}
