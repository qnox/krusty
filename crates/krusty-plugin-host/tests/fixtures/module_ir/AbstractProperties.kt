package shapes

interface Named {
    val name: String

    var count: Int
}

interface Tagged : Named

abstract class Base {
    abstract val id: Int

    open val rank: Int = 1

    protected abstract var mark: String
}

class Item : Named {
    override val name: String = "item"

    override var count: Int = 0
}

class Fixed(override val name: String, override var count: Int) : Tagged

abstract class Partial : Named

fun describe(named: Named): String = named.name + named.count

fun inherited(tagged: Tagged): String {
    tagged.count = 2
    return tagged.name
}

fun partial(partial: Partial): Int = partial.count

fun concrete(item: Item, fixed: Fixed, base: Base): Int = item.count + fixed.count + base.id + base.rank
