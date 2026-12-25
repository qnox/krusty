// MODULE: lib
// FILE: Producer.kt
package fixture.objectoverride

interface Root<T> {
    fun first(): T
}

interface Child<T> : Root<T> {
    override fun first(): T
}

abstract class Depth<T> : Root<T>

abstract class Middle<T> : Depth<T>(), Child<T>

class Box<T>(private val value: T) {
    val result: Root<T>
        get() = object : Middle<T>() {
            override fun first(): T = value
        }
}

fun read(value: String): Root<String> = Box(value).result

// MODULE: main(lib)
// FILE: Main.kt
import fixture.objectoverride.read

fun box(): String {
    val first = read("left")
    val second = read("right")
    check(second.first() == "right")
    check(first.first() == "left")
    return "OK"
}
