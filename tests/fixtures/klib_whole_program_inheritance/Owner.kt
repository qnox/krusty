package owner

interface Counter {
    fun count(extra: Int): Int
}

interface ChildCounter : Counter

private class ConcreteCounter : ChildCounter {
    override fun count(extra: Int): Int = 40 + extra
}

fun newCounter(): ChildCounter = ConcreteCounter()
