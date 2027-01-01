// `provideDelegate` over `MyPair<T, T>` where the delegate call leaves `X : Delegate<Y>` and `Y` open:
// the property's type fixes `Y`, and `X` follows its bound.
class MyPair<out A, out B>

interface Delegate<V> {
    operator fun getValue(a: Any?, b: Any?): V
}

fun <X : Delegate<Y>, Y> mat(): MyPair<X, Delegate<Y>> = MyPair()

operator fun <T> MyPair<T, T>.provideDelegate(a: Any?, b: Any?): T = object : Delegate<String> {
    override fun getValue(a: Any?, b: Any?): String = "OK"
} as T

fun box(): String {
    val x: String by mat()
    return x
}
