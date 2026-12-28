enum class Scoped {
    X {
        private fun secret() = 40

        fun Int.doubled() = this * 2

        fun own() = 100

        val viaRun = run { 5.doubled() }

        val viaWith = with(3) { doubled() + own() }

        inner class Inner {
            fun own() = 5

            fun hidden() = secret()

            fun both() = own() + this@X.own()

            fun inferred() = 7.doubled()
        }

        fun inferred() = 9.doubled()

        fun nested() = run { own() }

        override fun result(): String {
            val inner = Inner()
            return "$viaRun $viaWith ${inner.hidden()} ${inner.both()} ${inner.inferred()} ${inferred()} ${nested()}"
        }
    };

    abstract fun result(): String
}

fun box(): String {
    val result = Scoped.X.result()
    return if (result == "10 106 40 105 14 18 100") "OK" else result
}
