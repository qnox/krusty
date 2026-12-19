
interface Action { fun run() }
fun box(): String = try {
    object : Action {
        override fun run() {}
        val unreachable: Int = throw IllegalStateException()
    }.run()
    "FAIL"
} catch (_: IllegalStateException) {
    "OK"
}
