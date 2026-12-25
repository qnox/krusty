import kotlin.js.JsName

external fun hostAdd(left: Int, right: Int): Int
@JsName("hostGreet")
external fun greeting(name: String): String
external fun hostMap(value: Int, transform: (Int) -> Int): Int
external fun hostDescribe(flag: Boolean, name: String, render: (Boolean, String) -> String): String

fun main() {
    check(hostAdd(3, 4) == 7)
    check(greeting("krusty") == "hello krusty")
    val offset = 100
    check(hostMap(4) { it * 2 + offset } == 109)
    check(hostDescribe(true, "kotlin") { flag, name -> "$name:$flag" } == "KOTLIN:true")
    println("OK")
}
