package traces

class CustomException(message: String) : RuntimeException(message)
class OverrideException : RuntimeException("override") {
    override fun toString(): String = super.toString()
}

fun box(): String =
    RuntimeException("builtin").toString() + ";" +
        CustomException("custom").toString() + ";" +
        OverrideException().toString()
