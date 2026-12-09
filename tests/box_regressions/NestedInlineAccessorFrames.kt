// FILE: Inner.kt
var storage = "before"
inline var inner: String
    get() = storage
    set(value) {
        storage = value
    }
// FILE: Outer.kt
inline var outer: String
    get() = inner
    set(value) {
        inner = value
    }
// FILE: Box.kt
fun box(): String {
    outer = "OK"
    return outer
}
