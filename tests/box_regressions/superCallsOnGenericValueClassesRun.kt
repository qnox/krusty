interface Greeter {
    fun greet(): String = "K"
}
OPTIONAL_JVM_INLINE_ANNOTATION value class IntBound<T : Int>(val raw: T) : Greeter {
    override fun greet(): String = "O" + super<Greeter>.greet()
    fun identity(): Int = super.hashCode()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class TextBound<T : String>(val text: T) : Greeter {
    override fun greet(): String = text + super<Greeter>.greet()
    fun identity(): Int = super.hashCode()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Loose<T>(val value: T) : Greeter {
    override fun greet(): String = "O" + super<Greeter>.greet()
    fun identity(): Int = super.hashCode()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Stamp(val at: Long)
OPTIONAL_JVM_INLINE_ANNOTATION value class StampBound<T : Stamp>(val stamp: T) : Greeter {
    override fun greet(): String = "O" + super<Greeter>.greet()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class GreeterBound<T : Greeter>(val inner: T) : Greeter {
    override fun greet(): String = "O" + super<Greeter>.greet()
}
fun greets(greeter: Greeter): Boolean = greeter.greet() == "OK"
fun box(): String {
    IntBound(1).identity()
    TextBound("a").identity()
    Loose(null).identity()
    if (!greets(IntBound(1))) return "int"
    if (!greets(TextBound("O"))) return "text"
    if (!greets(Loose(null))) return "loose"
    if (!greets(StampBound(Stamp(7L)))) return "stamp"
    if (!greets(GreeterBound(IntBound(2)))) return "greeter"
    return "OK"
}
