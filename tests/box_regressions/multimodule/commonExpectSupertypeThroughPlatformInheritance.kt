// LANGUAGE: +MultiPlatformProjects

// MODULE: common
// FILE: Common.kt
package p

open class Base {
    open fun result(): String = "Fail"
}

expect class Entry() : Base

fun commonBox() = Entry().result()

// MODULE: platform()()(common)
// FILE: Platform.kt
package p

open class PlatformBase : Base() {
    override fun result() = "OK"
}

actual class Entry actual constructor() : PlatformBase()

fun box() = commonBox()
