// LANGUAGE: +MultiPlatformProjects

// MODULE: common
// FILE: Common.kt
expect interface Api {
    fun format(value: String): String
}

interface RefinedApi : Api

class Direct(delegate: Api) : Api by delegate
class Inherited(delegate: RefinedApi) : RefinedApi by delegate

// MODULE: platform()()(common)
// FILE: Platform.kt
actual interface Api {
    actual fun format(value: String): String
    fun format(value: Any): String
    var suffix: String
}

class Platform : RefinedApi {
    override fun format(value: String): String = value
    override fun format(value: Any): String = value.toString()
    override var suffix: String = "wrong"
}

fun box(): String {
    val implementation = Platform()
    val direct = Direct(implementation)
    val inherited = Inherited(implementation)
    direct.suffix = "K"
    val result = inherited.format("O") + inherited.suffix
    return if (direct.format(42) == "42" && result == "OK") "OK" else result
}
