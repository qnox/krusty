interface I {
    fun name(): String
}

fun box(): String {
    open class Local : I {
        override fun name() = "OK"
    }

    fun <T> run(value: T): String where T : I, T : Local {
        val lambda = { value.name() }
        return lambda()
    }

    return run(Local())
}
