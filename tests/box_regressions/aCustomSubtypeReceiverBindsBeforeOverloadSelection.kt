// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmName` is a JVM-only annotation; other targets have no equivalent.
// The same inference shape with repository-owned classifiers and a neutral callable name. This
// guards the generic receiver constraint independently of any stdlib `plus` realization.

open class Carrier<out T>
class Parcel<T> : Carrier<T>()
@JvmName("routeOne") fun <T> Carrier<T>.route(value: T): String = "one"
@JvmName("routeMany") fun <T> Carrier<T>.route(values: Iterable<T>): String = "many"
fun <E> forward(receiver: Parcel<E>, values: List<E>): String = receiver.route(values)
fun box(): String {
if (forward(Parcel<Int>(), listOf(1, 2)) != "many") return "collection"
if (Parcel<Int>().route(1) != "one") return "element"
return "OK"
}
