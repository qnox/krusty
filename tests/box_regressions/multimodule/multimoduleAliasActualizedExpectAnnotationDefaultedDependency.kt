// LANGUAGE: +MultiPlatformProjects
// MODULE: lib
// FILE: lib.kt
package lib

annotation class Lib(val x: Int = 0)

// MODULE: common
// FILE: common.kt
package p

expect annotation class A()

// MODULE: main(lib)()(common)
// FILE: main.kt
package p

actual typealias A = lib.Lib

@A
class Marked

fun box(): String {
    Marked()
    return "OK"
}
