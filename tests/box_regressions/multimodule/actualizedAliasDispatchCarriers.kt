// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: common.kt
expect class Token

interface CommonTransform {
    fun transform(value: Token): Token
}

interface StringTransform {
    fun transform(value: String): String
}

abstract class SharedTransform : CommonTransform, StringTransform {
    override fun transform(value: Token): Token = value
}

fun throughBoth(transform: SharedTransform, left: String, right: Token): String =
    "${transform.transform(left)}${transform.transform(right)}"

// MODULE: platform()()(common)
// FILE: platform.kt
actual typealias Token = String

class PlatformTransform : SharedTransform()

fun box(): String = throughBoth(PlatformTransform(), "O", "K")
