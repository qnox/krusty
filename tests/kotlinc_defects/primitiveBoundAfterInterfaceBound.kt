// A type parameter bounded by an interface first and by a primitive class second. kotlinc-native
// erases the parameter through the interface and reads the argument as the primitive, which its
// LLVM lowering rejects; the JVM compiles the call.
fun <X> same(x: X): X where X : Comparable<Int>, X : Int = x

fun box(): String = if (same<Int>(41) == 41) "OK" else "NOT_OK"
