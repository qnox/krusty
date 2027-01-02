// kotlinc maps every checked type argument of an inline call, `@InlineOnly` callees included, so a
// nested class that is only a type argument (`takeIf` at `List<Holder.Item>`) still gets its
// `InnerClasses` row in the caller.
class Generator {
    fun render(count: Int): String? {
        val items = Holder.make(count)
        return items
            .takeIf { it.isNotEmpty() }
            ?.let { Holder.join(it) }
    }
}

class Shapes {
    fun projected(): Boolean {
        val items: MutableList<out Holder.Other> = Holder.mutable()
        return items.takeIf { it.isEmpty() } != null
    }

    fun function(): Boolean {
        val consumer: (Holder.Other) -> Unit = Holder.consumer()
        return consumer.takeIf { true } != null
    }

    fun result(): Boolean {
        val supplier: () -> Holder.Other = Holder.supplier()
        return supplier.takeIf { true } != null
    }
}

private object Holder {
    fun make(count: Int): List<Item> = List(count) { Item(it) }

    fun mutable(): MutableList<Other> = mutableListOf()

    fun consumer(): (Other) -> Unit = {}

    fun supplier(): () -> Other = { Other(1) }

    fun join(items: List<Item>): String = items.joinToString(",") { it.value.toString() }

    data class Item(val value: Int)

    data class Other(val value: Int)
}

fun box(): String {
    if (Generator().render(0) != null) return "empty"
    val rendered = Generator().render(3)
    if (rendered != "0,1,2") return "rendered: $rendered"
    val shapes = Shapes()
    return if (shapes.projected() && shapes.function() && shapes.result()) "OK" else "shapes"
}
