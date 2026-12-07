// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: Common.kt
package p

expect open class Parent() {
    open fun first(): String
    open var second: String
}

class Child : Parent() {
    override fun first(): String = super.first()

    fun readAndWrite(): String {
        super.second = "K"
        return super.first() + super.second
    }
}

// MODULE: platform()()(common)
// FILE: Platform.kt
package p

actual open class Parent actual constructor() {
    actual open fun first(): String = "O"
    actual open var second: String = "unused"
}

fun box(): String = Child().readAndWrite()
