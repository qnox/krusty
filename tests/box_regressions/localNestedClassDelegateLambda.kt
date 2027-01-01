// The classes nested in a local class name their delegate and member lambdas after the member
// that writes them.

fun f(): String {
    class H {
        inner class I {
            val lz by lazy { "O" }

            fun read(): String {
                val tail = { "K" }
                return tail()
            }
        }
    }
    val inner = H().I()
    return inner.lz + inner.read()
}

fun box(): String = f()
