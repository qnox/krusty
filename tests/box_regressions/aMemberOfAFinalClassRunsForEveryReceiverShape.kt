// WITH_STDLIB

// Members of classes and enums that are final by declaration, called through every receiver shape, next
// to members that an override replaces. A call that names a final class's member runs that
// member; a call through an open supertype runs the receiver's own override.

interface Named {
    fun name(): String
    fun greeting(): String = "hello " + name()
}

open class Base(val seed: Int) : Named {
    open fun step(x: Int): Int = x + seed
    fun closed(x: Int): Int = step(x) * 2
    override fun name(): String = "base"
}

class Leaf(seed: Int) : Base(seed) {
    override fun step(x: Int): Int = x - seed
    override fun name(): String = "leaf"
    fun own(x: Int): Int = step(x) + closed(x)

    companion object {
        var made = 0
        fun make(seed: Int): Leaf {
            made++
            return Leaf(seed)
        }
    }
}

class Plain(private val factor: Int) {
    var calls = 0
    fun scale(x: Int): Int {
        calls++
        return x * factor
    }
    fun twice(x: Int): Int = scale(scale(x))
    override fun toString(): String = "Plain($factor)"
    override fun equals(other: Any?): Boolean = other is Plain && other.factor == factor
    override fun hashCode(): Int = factor
}

data class Point(val x: Int, val y: Int) {
    fun sum(): Int = x + y
}

object Counter {
    private var next = 0
    val log = StringBuilder()
    fun take(): Int {
        log.append(next)
        return next++
    }
}

enum class Mode {
    Add { override fun apply(x: Int) = x + 1 },
    Double {
        override fun apply(x: Int) = x * 2
        override fun weight() = 7
    };

    abstract fun apply(x: Int): Int
    open fun weight(): Int = 1
    fun label(): String = name.lowercase()
    fun weighed(x: Int): Int = apply(x) * weight()
}

// No entry has a body, so nothing extends the enum.
enum class Scale(val scale: Int) {
    One(1),
    Ten(10);

    fun times(x: Int): Int = x * scale
    fun next(): Scale = entries[(ordinal + 1) % entries.size]
}

fun scaled(scale: Scale, x: Int): Int = scale.times(x) + scale.next().scale

sealed class Shape {
    abstract fun area(): Int
    class Square(val side: Int) : Shape() {
        override fun area(): Int = side * side
    }
    object Empty : Shape() {
        override fun area(): Int = 0
    }
}

class Generic<T>(val value: T) {
    fun get(): T = value
    fun <R> map(f: (T) -> R): Generic<R> = Generic(f(value))
}

fun throughBase(b: Base, x: Int): Int = b.step(x) + b.closed(x)

fun onNull(p: Plain?): String =
    try {
        p!!.scale(Counter.take() + 2).toString()
    } catch (e: NullPointerException) {
        "npe"
    }

fun box(): String {
    val leaf = Leaf.make(3)
    if (Leaf.made != 1) return "fail made: ${Leaf.made}"
    if (leaf.step(10) != 7) return "fail leaf.step: ${leaf.step(10)}"
    if (leaf.closed(10) != 14) return "fail leaf.closed: ${leaf.closed(10)}"
    if (leaf.own(10) != 21) return "fail leaf.own: ${leaf.own(10)}"
    if (leaf.name() != "leaf") return "fail leaf.name"
    if (leaf.greeting() != "hello leaf") return "fail leaf.greeting: ${leaf.greeting()}"
    if (throughBase(leaf, 10) != 21) return "fail base view of leaf: ${throughBase(leaf, 10)}"
    if (throughBase(Base(3), 10) != 39) return "fail base: ${throughBase(Base(3), 10)}"
    val named: Named = leaf
    if (named.name() != "leaf") return "fail interface view"

    val plain = Plain(3)
    if (plain.twice(2) != 18) return "fail twice: ${plain.twice(2)}"
    if (plain.calls != 2) return "fail calls: ${plain.calls}"
    if (plain.toString() != "Plain(3)") return "fail toString"
    val any: Any = plain
    if (any.toString() != "Plain(3)") return "fail toString through Any"
    if (plain != Plain(3) || plain.hashCode() != 3) return "fail equals"
    val maybe: Plain? = plain
    if (maybe?.scale(2) != 6) return "fail safe call"

    if (Point(1, 2).sum() != 3) return "fail data member"
    if (Point(1, 2).copy(y = 5).sum() != 6) return "fail data copy"

    if (onNull(null) != "npe") return "fail null receiver: ${onNull(null)}"
    if (onNull(plain) != "6") return "fail non-null receiver"
    if (Counter.log.toString() != "0") return "fail evaluation order: ${Counter.log}"

    if (Mode.Add.apply(3) != 4 || Mode.Double.apply(3) != 6) return "fail enum entry member"
    if (Mode.Double.label() != "double") return "fail enum final member"
    if (Mode.Add.weight() != 1 || Mode.Double.weight() != 7) return "fail enum entry override"
    if (Mode.entries.map { it.weighed(3) } != listOf(4, 42)) return "fail enum member over overrides"
    if (scaled(Scale.One, 5) != 15 || scaled(Scale.Ten, 5) != 51) return "fail plain enum"
    if (Scale.Ten.times(2) != 20) return "fail plain enum entry"
    var total = 0
    for (mode in Mode.entries) total += mode.apply(10)
    if (total != 31) return "fail enum loop: $total"

    val shapes = listOf(Shape.Square(3), Shape.Empty, Shape.Square(2))
    if (shapes.sumOf { it.area() } != 13) return "fail sealed"
    if (Shape.Square(4).area() != 16) return "fail sealed leaf"
    if (Shape.Empty.area() != 0) return "fail sealed object"

    val generic = Generic(20).map { it + 1 }.map { it.toString() }
    if (generic.get() != "21") return "fail generic: ${generic.get()}"

    val literal = object : Base(1) {
        override fun step(x: Int): Int = x * 100
        fun extra(): Int = closed(1)
    }
    if (literal.extra() != 200) return "fail object literal: ${literal.extra()}"
    if (throughBase(literal, 1) != 300) return "fail base view of object literal"

    return "OK"
}
