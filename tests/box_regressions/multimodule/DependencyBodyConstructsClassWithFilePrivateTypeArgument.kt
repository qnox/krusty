// A library body constructs a class private to its library whose superclass applies another class
// private to the same file as a type argument: the class's initialization names a file-local
// classifier in its supertype and in its superclass delegation, on every lane (on Native and Wasm
// the bodies are lowered from the library's KLIB).
// MODULE: lib
private class Payload(val value: Int)

private abstract class Holder<T>(val item: T)

private class Wrapped(value: Int) : Holder<Payload>(Payload(value))

fun unwrap(value: Int): Int = Wrapped(value).item.value

// MODULE: main(lib)
fun box(): String {
    val unwrapped = unwrap(42)
    return if (unwrapped == 42) "OK" else unwrapped.toString()
}
