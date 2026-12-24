enum class Mode {
    FAST {
        fun <T> wrap(x: T): T = x
        override fun run(): String = wrap("O") + wrap("K")
    };

    abstract fun run(): String
}

fun box(): String = Mode.FAST.run()
