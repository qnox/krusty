interface Greeter {
    fun greet(): String = "K"
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Tag(val code: Long) : Greeter {
    override fun greet(): String = "O" + super<Greeter>.greet()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Id(val raw: Int) {
    fun identity(): Int = super.hashCode()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class Name(val text: String) : Greeter {
    override fun greet(): String = text + super<Greeter>.greet()
    fun identity(): Int = super.hashCode()
}
OPTIONAL_JVM_INLINE_ANNOTATION value class MaybeName(val text: String?) : Greeter {
    override fun greet(): String = super<Greeter>.greet()
    fun identity(): Int = super.hashCode()
}
fun box(): String {
    Id(1).identity()
    Name("a").identity()
    MaybeName(null).identity()
    val a: Greeter = Name("a")
    val b: Greeter = MaybeName("b")
    val c: Greeter = MaybeName(null)
    if (a.greet() + b.greet() + c.greet() != "aKKK") return "names"
    val greeter: Greeter = Tag(42L)
    return greeter.greet()
}
