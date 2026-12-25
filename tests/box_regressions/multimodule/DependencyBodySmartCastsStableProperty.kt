// A library body that smart casts a stable member property after a null test reads it as its
// non-null type, as a source read does, on every lane: on Native and Wasm the body is lowered from
// the library's KLIB, where kotlinc serializes the narrowed read as the bare getter call.
// MODULE: lib
class Holder(val name: String?)

fun lengthOf(holder: Holder): Int = if (holder.name != null) holder.name.length else -1

fun lengthOrZero(holder: Holder): Int {
    if (holder.name == null) return 0
    return holder.name.length
}

// MODULE: main(lib)
fun box(): String {
    val present = lengthOf(Holder("abc"))
    val absent = lengthOf(Holder(null))
    val early = lengthOrZero(Holder("hello")) + lengthOrZero(Holder(null))
    return if (present == 3 && absent == -1 && early == 5) "OK" else "$present $absent $early"
}
