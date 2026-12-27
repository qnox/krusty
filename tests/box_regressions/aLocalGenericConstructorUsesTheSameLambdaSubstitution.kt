// FILE: Main.kt
package repro
class Entry(val id: String)
fun box(): String {
class Local<T>(val value: T, val render: (T) -> String)
val local = Local(Entry("local")) { entry -> entry.id }
return if (local.render(local.value) == "local") "OK" else "fail"
}
