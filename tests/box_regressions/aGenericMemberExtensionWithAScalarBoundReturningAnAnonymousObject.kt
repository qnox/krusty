class Wrapper {
    private fun <T : Int> T.boxed() = object {
        fun unwrap(): T = this@boxed
    }
    fun run(): Int = 1.boxed().unwrap() + 1
}
fun box(): String = if (Wrapper().run() == 2) "OK" else "FAIL"
