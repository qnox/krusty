// PLATFORM-SPECIFIC: Wasm WASI uses simple throwable names in Kotlin 2.4.21 and qualified names from 2.5.0.
package traces

class CustomException(message: String) : RuntimeException(message)
class OverrideException : RuntimeException("override") {
    override fun toString(): String = super.toString()
}

fun box(): String =
    RuntimeException("builtin").toString() + ";" +
        CustomException("custom").toString() + ";" +
        OverrideException().toString()
