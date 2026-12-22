class Holder<T>

fun <T> Holder<T>.make(produce: () -> T): T = produce()

fun seed(value: Int = 0): String = if (value == 0) "OK" else "unexpected argument"
fun seed(value: Boolean = false): Int = if (value) 1 else 0

fun fromReceiver(box: Holder<String>) = box.make(::seed)

fun box(): String = fromReceiver(Holder<String>())
