interface Signal { fun text(): String }
enum class EntryHost(val label: String) {
    TWO("two") {
        val viaLambda: () -> String = { TWO.label }
        val qualified: Signal = object : Signal { override fun text(): String = EntryHost.TWO.label }
        inner class Deep {
            fun get(): Signal = object : Signal { override fun text(): String = TWO.label }
        }
        fun direct(): String = TWO.label
        override fun read() = direct() + viaLambda() + qualified.text() + Deep().get().text()
    };
    abstract fun read(): String
}
fun box(): String = if (EntryHost.TWO.read() == "twotwotwotwo") "OK" else EntryHost.TWO.read()
