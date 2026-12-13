package fixture.inheritedbound

open class Counter {
    var count: Int = 0
        private set

    fun increment() {
        count += 1
    }

    fun sameClassCallback(): () -> Unit = ::increment
}

class Queue : Counter() {
    val callback: () -> Unit = ::increment
}
