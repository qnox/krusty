// What a class nested in a local class declares is named like anything else declared locally.

interface I {
    fun get(): String
}

fun box(): String {
    class L {
        inner class M {
            val obj = object : I {
                override fun get() = "O"
            }

            fun lambda(): () -> String = { "K" }

            suspend fun later() {}

            fun local(): String {
                class Deep {
                    inner class Deeper {
                        suspend fun later() {}

                        val obj = object : I {
                            override fun get() = ""
                        }
                    }
                }
                return Deep().Deeper().obj.get()
            }
        }

        fun m() = M()
    }
    val m = L().m()
    return m.obj.get() + m.lambda()() + m.local()
}
