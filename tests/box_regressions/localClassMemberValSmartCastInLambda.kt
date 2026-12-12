// A default-getter `val` member of a local class or object expression is a stable smart-cast
// subject, including from a lambda or a nested object inside the member that tests it.
class V(val tag: String) {
    fun ok() = tag
}

abstract class Base {
    abstract fun validate(): String
}

fun <T> exec(block: () -> T): T = block()

fun objectExpression(on: Boolean): Base = object : Base() {
    private val validator = if (on) V("O") else null
    override fun validate(): String = exec {
        if (validator != null) exec { validator.ok() } else "none"
    }
}

fun localClass(on: Boolean): String {
    class Local {
        private val validator = if (on) V("K") else null
        fun validate(): String = if (validator != null) validator.ok() else "none"
    }
    return Local().validate()
}

fun nestedObject(on: Boolean): String {
    class Local {
        val validator = if (on) V("!") else null
        fun validate(): String {
            if (validator == null) return "none"
            val inner = object : Base() {
                override fun validate(): String = validator.ok()
            }
            return inner.validate()
        }
    }
    return Local().validate()
}

fun box(): String {
    if (objectExpression(false).validate() != "none") return "fail absent"
    val result = objectExpression(true).validate() + localClass(true) + nestedObject(true)
    return if (result == "OK!") "OK" else result
}
