// A library body that calls an inline function which itself calls another, 36 levels deep,
// expands every level at its call. Each expansion numbers the locals of the body it copies, a body
// an inner expansion already numbered, so the numbering must not grow with the levels below it.
// MODULE: lib
// FILE: Library.kt
package fixture

inline fun f0(x: Int): Int {
    val a = x + 1
    return a
}

inline fun f1(x: Int): Int {
    val a = f0(x)
    return a + 1
}

inline fun f2(x: Int): Int {
    val a = f1(x)
    return a + 1
}

inline fun f3(x: Int): Int {
    val a = f2(x)
    return a + 1
}

inline fun f4(x: Int): Int {
    val a = f3(x)
    return a + 1
}

inline fun f5(x: Int): Int {
    val a = f4(x)
    return a + 1
}

inline fun f6(x: Int): Int {
    val a = f5(x)
    return a + 1
}

inline fun f7(x: Int): Int {
    val a = f6(x)
    return a + 1
}

inline fun f8(x: Int): Int {
    val a = f7(x)
    return a + 1
}

inline fun f9(x: Int): Int {
    val a = f8(x)
    return a + 1
}

inline fun f10(x: Int): Int {
    val a = f9(x)
    return a + 1
}

inline fun f11(x: Int): Int {
    val a = f10(x)
    return a + 1
}

inline fun f12(x: Int): Int {
    val a = f11(x)
    return a + 1
}

inline fun f13(x: Int): Int {
    val a = f12(x)
    return a + 1
}

inline fun f14(x: Int): Int {
    val a = f13(x)
    return a + 1
}

inline fun f15(x: Int): Int {
    val a = f14(x)
    return a + 1
}

inline fun f16(x: Int): Int {
    val a = f15(x)
    return a + 1
}

inline fun f17(x: Int): Int {
    val a = f16(x)
    return a + 1
}

inline fun f18(x: Int): Int {
    val a = f17(x)
    return a + 1
}

inline fun f19(x: Int): Int {
    val a = f18(x)
    return a + 1
}

inline fun f20(x: Int): Int {
    val a = f19(x)
    return a + 1
}

inline fun f21(x: Int): Int {
    val a = f20(x)
    return a + 1
}

inline fun f22(x: Int): Int {
    val a = f21(x)
    return a + 1
}

inline fun f23(x: Int): Int {
    val a = f22(x)
    return a + 1
}

inline fun f24(x: Int): Int {
    val a = f23(x)
    return a + 1
}

inline fun f25(x: Int): Int {
    val a = f24(x)
    return a + 1
}

inline fun f26(x: Int): Int {
    val a = f25(x)
    return a + 1
}

inline fun f27(x: Int): Int {
    val a = f26(x)
    return a + 1
}

inline fun f28(x: Int): Int {
    val a = f27(x)
    return a + 1
}

inline fun f29(x: Int): Int {
    val a = f28(x)
    return a + 1
}

inline fun f30(x: Int): Int {
    val a = f29(x)
    return a + 1
}

inline fun f31(x: Int): Int {
    val a = f30(x)
    return a + 1
}

inline fun f32(x: Int): Int {
    val a = f31(x)
    return a + 1
}

inline fun f33(x: Int): Int {
    val a = f32(x)
    return a + 1
}

inline fun f34(x: Int): Int {
    val a = f33(x)
    return a + 1
}

inline fun f35(x: Int): Int {
    val a = f34(x)
    return a + 1
}

fun entry(x: Int): Int = f35(x)

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    val result = entry(1)
    return if (result == 37) "OK" else "FAIL $result"
}
