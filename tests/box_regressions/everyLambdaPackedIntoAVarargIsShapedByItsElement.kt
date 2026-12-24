// FILE: Main.kt
package repro
class Endpoint(val path: String, val method: String)
fun describeAll(vararg selectors: (Endpoint) -> String): String =
selectors.joinToString(",") { it(Endpoint("/a", "GET")) }
fun box(): String {
val none = describeAll()
val one = describeAll({ it.path })
val two = describeAll({ it.path }, { it.method })
val three = describeAll({ it.path }, { it.method }, { it.path + it.method })
if (none != "") return "fail none: " + none
if (one != "/a") return "fail one: " + one
if (two != "/a,GET") return "fail two: " + two
if (three != "/a,GET,/aGET") return "fail three: " + three
return "OK"
}
