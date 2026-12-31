// A class delegating an interface has its members, so a subclass overrides them: a call through the
// delegating class reaches the override, also where the two carry values differently.

interface Shape<T> {
    val name: Any
    var size: T
    fun area(): Any
    fun grow(by: T): T
    fun kept(): Int = 1
}

class Square(override var size: Int) : Shape<Int> {
    override val name: Any get() = "square"
    override fun area(): Any = size * size
    override fun grow(by: Int): Int {
        val grown = size + by
        size = grown
        return grown
    }
}

open class Drawn(shape: Shape<Int>) : Shape<Int> by shape

class Doubled(shape: Shape<Int>) : Drawn(shape) {
    override val name: String get() = "doubled"
    override var size: Int
        get() = super.size * 2
        set(value) {
            super.size = value + 1
        }
    override fun area(): Int = 7
    override fun grow(by: Int): Int = super.grow(by * 2)
}

open class Counted(shape: Shape<Int>) : Drawn(shape) {
    override fun area(): Int = 9
}

class CountedTwice(shape: Shape<Int>) : Counted(shape) {
    override fun area(): Int = 18
}

// A subclass that delegates again overrides what its superclass delegates.
class Redrawn(first: Shape<Int>, second: Shape<Int>) : Drawn(first), Shape<Int> by second

fun describe(drawn: Drawn): String {
    drawn.size = 3
    return "${drawn.name} ${drawn.size} ${drawn.area()} ${drawn.grow(2)} ${drawn.kept()}"
}

fun <T> describe(shape: Shape<T>, by: T): String {
    shape.size = by
    return "${shape.name} ${shape.size} ${shape.area()} ${shape.grow(by)} ${shape.kept()}"
}

fun local(shape: Shape<Int>): Drawn {
    class Local : Drawn(shape) {
        override val name: Any get() = "local"
        override fun area(): Int = 5
        override fun grow(by: Int): Int = by
    }
    return Local()
}

fun nested(shape: Shape<Int>): String {
    open class Inner : Shape<Int> by shape
    class Last : Inner() {
        override val name: String get() = "last"
        override var size: Int = 4
        override fun area(): Int = 6
    }
    val inner: Inner = Last()
    inner.size = 8
    return "${inner.name} ${inner.size} ${inner.area()} ${inner.grow(1)}"
}

fun box(): String {
    val results = listOf(
        describe(Drawn(Square(1))),
        describe(Doubled(Square(1))),
        describe(Counted(Square(1))),
        describe(CountedTwice(Square(1))),
        describe(Redrawn(Square(1), Doubled(Square(1)))),
        describe(Doubled(Square(1)), 3),
        describe(local(Square(1))),
        nested(Square(1)),
    )
    val expected = listOf(
        "square 3 9 5 1",
        "doubled 8 7 8 1",
        "square 3 9 5 1",
        "square 3 18 5 1",
        "doubled 8 7 8 1",
        "doubled 8 7 10 1",
        "local 3 5 2 1",
        "last 8 6 2",
    )
    for (index in results.indices) {
        if (results[index] != expected[index]) return "$index: ${results[index]}"
    }
    return "OK"
}
