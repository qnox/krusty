inline class V<T : Int>(val value: T)
data class Data(val item: V<Int>)
class Entry : Map.Entry<V<Int>, V<Int>> {
override val key: V<Int> get() = V(2)
override val value: V<Int> get() = V(3)
}
fun box(): String {
if (Data(V(1)).component1().value != 1) return "component"
val entry: Map.Entry<V<Int>, V<Int>> = Entry()
return if (entry.key.value + entry.value.value == 5) "OK" else "entry"
}
