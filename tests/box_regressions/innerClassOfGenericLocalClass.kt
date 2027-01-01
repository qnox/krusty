// An inner class of a local class names its outer class's type parameters and those the local
// class captures, so it is constructed, applied and signed like an inner class anywhere else.

fun unrelated(): String {
    class Holder<T> {
        inner class Item<U>

        fun item() = Item<Int>()
    }
    Holder<String>().item()
    return "O"
}

fun <S> captured(value: S): String {
    class Holder<T> {
        inner class Item<U> {
            inner class Part {
                fun all(t: T, u: U, s: S): String = "$t$u$s"
            }

            fun part() = Part()
        }

        fun item() = Item<Int>()

        fun swapped() = Item<S>().Part()
    }
    val holder = Holder<String>()
    return holder.item().Part().all("", 0, value) + holder.swapped().all("", value, value)
}

class Top<T> {
    fun nested(): String {
        class Holder<V> {
            inner class Item {
                fun self() = this
            }

            fun item() = Item()
        }
        Holder<T>().item().self()
        return "K"
    }
}

fun nonGeneric(): String {
    class Holder {
        inner class Item

        fun item() = Item()
    }
    Holder().item()
    return ""
}

fun box(): String {
    val values = captured("!")
    if (values != "0!!!") return values
    return unrelated() + Top<Int>().nested() + nonGeneric()
}
