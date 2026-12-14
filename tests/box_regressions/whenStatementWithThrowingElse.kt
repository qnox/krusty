// WITH_STDLIB
class A { fun foo(x: Int = 32): String = "OK" }
var result = "failed"
fun whoops(x: Any) {
when (x) {
is A -> result = x.foo()
else -> throw AssertionError()
}
}
fun box(): String {
whoops(A())
return result
}
