// A parameter or local of a class nested in a local class shadows the enclosing function's value
// of the same name, so the local class captures nothing for it.

fun shadowed(s: String, t: String): String {
    class Holder {
        inner class Sized(t: String) {
            val length = t.length

            init {
                check(t.length == length)
            }
        }

        inner class Item {
            var stored: String = ""
                set(s) {
                    field = s
                }

            fun echo(s: String): String = "$s"

            inner class Part {
                fun echo(s: String) = s

                fun local(): String {
                    val t = ""
                    return t
                }
            }
        }
    }
    val item = Holder().Item()
    item.stored = s
    check(Holder().Sized(s).length == 1)
    return item.stored + Holder().Item().Part().echo("") + Holder().Item().Part().local()
}

fun captured(s: String): String {
    class Holder {
        inner class Item {
            fun own(s: String): String = s

            fun enclosing(): String = s
        }
    }
    return Holder().Item().own("") + Holder().Item().enclosing()
}

fun box(): String = shadowed("O", "") + captured("K")
