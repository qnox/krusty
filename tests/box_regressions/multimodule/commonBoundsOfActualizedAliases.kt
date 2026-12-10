// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: common.kt
expect interface Left
expect interface Right

expect class Holder<T> where T : Left, T : Right {
    fun get(value: T): T
}

fun <T> read(holder: Holder<T>, value: T): T where T : Left, T : Right = holder.get(value)

// MODULE: platform()()(common)
// FILE: platform.kt
interface PlatformLeft {
    val left: String
}

interface PlatformRight {
    val right: String
}

actual typealias Left = PlatformLeft
actual typealias Right = PlatformRight

actual class Holder<T> where T : PlatformLeft, T : PlatformRight {
    actual fun get(value: T): T = value
}

class Both(override val left: String, override val right: String) : PlatformLeft, PlatformRight

fun box(): String {
    val pair = read(Holder<Both>(), Both("O", "K"))
    return pair.left + pair.right
}
