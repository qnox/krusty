// The generic result used as a RECEIVER of a member call on the value class itself. The unbox and
// the re-box have to agree: `equals` takes the boxed receiver, so a wrong intermediate wrapper
// surfaces as the `Integer` round trip the reported shape showed.

fun <T> ident(t: T): T = t
fun box(): String {
val s: Any = "x"
return if (!ident(5u).equals(s)) "OK" else "bad"
}
