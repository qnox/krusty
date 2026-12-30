// WITH_STDLIB

object Counter {
    private var count = 0
    val label: String get() = "counter"
    fun next(): Int = ++count
}

class Plain(val base: Int) {
    var scale = 1
    fun scaled(): Int = base * scale
    override fun toString(): String = "Plain($base)"
}

open class Shape {
    open fun name(): String = "shape"
    fun describe(): String = "a " + name()
}

class Square : Shape() {
    override fun name(): String = "square"
}

enum class Mode {
    PLAIN,
    LOUD {
        override fun say(word: String): String = word.uppercase()
    };

    open fun say(word: String): String = word
}

abstract class Animal {
    abstract fun sound(): String
}

class Dog : Animal() {
    override fun sound(): String = "woof"
}

fun box(): String {
    if (Counter.next() != 1 || Counter.next() != 2) return "object function"
    if (Counter.label != "counter") return "object property"
    val plain = Plain(3)
    plain.scale = 4
    if (plain.scaled() != 12) return "final class member: ${plain.scaled()}"
    if (plain.toString() != "Plain(3)") return "final class override"
    val shape: Shape = Square()
    if (shape.describe() != "a square") return "open class override: ${shape.describe()}"
    if (Shape().describe() != "a shape") return "open class itself"
    if (Mode.LOUD.say("hi") != "HI" || Mode.PLAIN.say("hi") != "hi") return "enum entry body"
    val animal: Animal = Dog()
    if (animal.sound() != "woof") return "abstract class"
    return "OK"
}
