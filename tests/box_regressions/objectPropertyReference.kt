import kotlin.reflect.KProperty0

object Counter {
    val text: String = "t"
    var count: Int = 4
}

fun box(): String {
    val text: KProperty0<String> = Counter::text
    val count = Counter::count
    count.set(count.get() + 1)
    return if (text.get() == "t" && Counter.count == 5) "OK" else "FAIL: ${text.get()} ${Counter.count}"
}
