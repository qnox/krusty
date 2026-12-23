import kotlin.reflect.KProperty

class Delegate<T>(val data: T)

operator fun Delegate<*>.getValue(receiver: Any?, p: KProperty<*>): String = "OK"
operator fun <T> Delegate<T>.setValue(receiver: Any?, p: KProperty<*>, value: T) {}
@Suppress("UNCHECKED_CAST")
operator fun <T> String.provideDelegate(receiver: Any?, p: Any): Delegate<T> = Delegate(this as T)

var test3: String by "OK3"
var test4: String by "OK4".provideDelegate(null, "")

fun box(): String {
    test3 = "x"
    test4 = "y"
    return if (test3 == "OK" && test4 == "OK") "OK" else "fail"
}
