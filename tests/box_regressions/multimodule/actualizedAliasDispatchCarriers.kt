// LANGUAGE: +MultiPlatformProjects
// MODULE: common
// FILE: common.kt
expect class Token

interface CommonTransform {
    var saved: Token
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

fun throughProperty(transform: CommonTransform, value: Token): Token {
    transform.saved = value
    return transform.saved
}

// MODULE: platform()()(common)
// FILE: platform.kt
actual typealias Token = String

class PlatformTransform : SharedTransform() {
    override var saved: String = ""
}

fun box(): String {
    val transform = PlatformTransform()
    return throughBoth(transform, "O", throughProperty(transform, "K"))
}
