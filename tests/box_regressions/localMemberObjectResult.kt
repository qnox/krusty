// A method's inferred result reads a member of an object that a property of the same local class
// declares, whose own result depends on a nested class.

fun literal(): String {
    val holder = object {
        inner class Item {
            val text = "O"
        }

        val reader = object {
            fun read(item: Item) = item.text
        }

        fun value() = reader.read(Item())
    }
    return holder.value()
}

fun local(): String {
    class Holder {
        inner class Item {
            val text = "K"
        }

        val reader = object {
            fun read() = Item().text
        }

        fun value() = reader.read()
    }
    return Holder().value()
}

fun nested(): String {
    val holder = object {
        inner class Item {
            val text = "!"
        }

        val outer = object {
            val inner = object {
                fun read() = Item().text
            }
        }

        fun value() = outer.inner.read()
    }
    return holder.value()
}

fun box(): String = if (literal() + local() + nested() == "OK!") "OK" else "fail"
