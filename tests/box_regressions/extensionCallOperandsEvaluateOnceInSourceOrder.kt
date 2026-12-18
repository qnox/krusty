class Api(val tag: String)
fun Api.label(n: Int): String = tag + n
fun Api.labelled(n: Int, suffix: String = "!"): String = tag + n + suffix
var calls = 0
fun api(): Api {
calls += 1
return Api("a")
}
fun count(): Int {
calls += 10
return calls
}
fun fromParameter(a: Api): String = a.label(1)
fun fromCalls(): String = api().label(count())
fun withDefault(): String = api().labelled(count())
class Scope(val name: String) {
fun Api.scoped(n: Int): String = name + tag + n
fun go(a: Api): String = a.scoped(count())
}
fun box(): String {
val r = fromCalls() + withDefault() + Scope("s").go(api())
return if (r == "a11a22!sa33" && calls == 33) "OK" else "F:$r:$calls"
}
