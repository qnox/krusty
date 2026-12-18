class Api(val tag: String)
var log = ""
fun api(): Api {
log += "r"
return Api("a")
}
fun count(): Int {
log += "v"
return 1
}
fun scope(): String {
log += "c"
return "x"
}
context(c: String) fun Api.contextual(n: Int): String = c + tag + n
context(c: String) fun inContext(): String = api().contextual(count())
fun String.drive(): String = inContext()
fun box(): String {
val r = scope().drive()
return if (r == "xa1" && log == "crv") "OK" else "F:$r:$log"
}
