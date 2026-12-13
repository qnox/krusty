package fixture.loopguard

private class Cell<T>(var value: T)

abstract class Node<N : Node<N>> {
    abstract val removed: Boolean

    private val previousCell = Cell<N?>(null)

    var previous: N?
        get() = previousCell.value
        set(value) {
            previousCell.value = value
        }

    fun firstAliveBefore(): N? {
        var candidate = previous
        while (candidate !== null && candidate.removed) {
            candidate = candidate.previousCell.value
        }
        return candidate
    }
}

class Link(override val removed: Boolean) : Node<Link>()
