// MODULE: lib
// FILE: Producer.kt
package fixture.privateapplication

abstract class Parent<T> {
    protected fun consume(value: T): Int = 17
    protected fun consume(value: String): Int = -1
}

private class Token

private class Child : Parent<Token>() {
    fun invokeInherited(): Int = consume(Token())
}

fun invokeThroughPrivateArgument(): Int = Child().invokeInherited()

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture.privateapplication

fun box(): String {
    return if (invokeThroughPrivateArgument() == 17) "OK" else "wrong inherited declaration"
}
