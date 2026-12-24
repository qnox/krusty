// MODULE: common
// FILE: common.kt
package p

expect open class Base() {
    fun id(): String
}

class Derived : Base()

// MODULE: main()()(common)
// FILE: main.kt
package p

open class PlatformBase {
    fun id(): String = "OK"
}

actual typealias Base = PlatformBase

fun box(): String = Derived().id()
