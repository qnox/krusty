// An inline function whose body constructs a sealed class's nested subclass: the standalone body
// resolves the nested constructor in its own file's scope (`nullCheckOptimization/trivialInstanceOf`).
// FILE: Lib.kt
sealed class A {
    class B : A()
    class C : A()
}
inline fun foo(): A = A.B()
// FILE: Main.kt
fun box(): String {
    val a: A = foo()
    val b: Boolean
    when (a) {
        is A.B -> b = true
        is A.C -> b = false
    }
    return if (b) "OK" else "FAIL"
}
