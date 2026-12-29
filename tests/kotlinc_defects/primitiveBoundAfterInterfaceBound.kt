// A type parameter bounded by an interface first and by a primitive class second. kotlinc-native
// erases the parameter through the interface and reads the argument as the primitive, which its
// LLVM lowering rejects; the JVM compiles the call. The function is declared in the file that
// calls it and in another file of the module.
// FILE: lib.kt
fun <X> sameFromAnotherFile(x: X): X where X : Comparable<Int>, X : Int = x

// FILE: main.kt
fun <X> same(x: X): X where X : Comparable<Int>, X : Int = x

fun box(): String {
    if (same<Int>(41) != 41) return "NOT_OK"
    return if (sameFromAnotherFile<Int>(42) == 42) "OK" else "NOT_OK"
}
