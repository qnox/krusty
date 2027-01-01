// The members of a local class, of an anonymous object and of the classes nested in them name
// each other's member classes in their signatures.

fun local(): String {
    class Holder {
        fun take(item: Item): Item = item

        inner class Item {
            val text = "O"

            inner class Part {
                val text = ""
            }

            fun take(part: Part): String = part.text
        }

        inner class Other {
            fun take(item: Item): String = item.text
        }

        val kept: Item? = null

        fun all(items: List<Item>): String = items.first().text

        fun run(): String {
            val item = take(Item())
            return Other().take(item) + item.take(item.Part()) + (kept?.text ?: "")
        }
    }
    return Holder().run()
}

fun anonymous(): String {
    val holder = object {
        inner class Item {
            val text = "K"
        }

        fun take(item: Item): Item = item

        fun run(): String = take(Item()).text
    }
    return holder.run()
}

fun box(): String = local() + anonymous()
