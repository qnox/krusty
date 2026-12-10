// A declared `Box<out List<String>>` still pins the variable of `Box<List<T>>` through the shape
// inside the projection, so the call infers `T = String` without an argument to say so.
class Box<out V>(val value: V)

fun <T> make(): Box<List<T>> = Box(emptyList())

fun box(): String {
    val x: Box<out List<String>> = make()
    return if (x.value.isEmpty()) "OK" else "fail"
}
