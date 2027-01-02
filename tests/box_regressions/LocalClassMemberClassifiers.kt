// A local class's member classes declare classes of their own, named under the member class.
fun box(): String {
    class Outer(val o: String) {
        inner class Inner {
            val held = object { fun value() = o }

            inner class Deeper {
                fun value(): String {
                    class Local {
                        fun value() = object { fun value() = held.value() }.value()
                    }
                    return Local().value()
                }
            }
        }

        fun anonymous(): String {
            val wrapper = object {
                inner class Member {
                    fun value() = object { fun value() = "K" }.value()
                }

                fun value() = Member().value()
            }
            return wrapper.value()
        }
    }
    val outer = Outer("O")
    return outer.Inner().Deeper().value() + outer.anonymous()
}
