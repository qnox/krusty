// `value!!` of a type parameter bounded by a nullable value class, put where any value fits.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Num(val number: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Anything(val value: Any)

fun take(value: Any?): Any? = value
fun <T> same(value: T): T = value

fun <T : Name?> nameInAList(value: T): List<Any> {
    val list = listOf(value!!)
    return list
}
fun <T : Name?> sameName(value: T): Any = same(value!!)
fun <T : Name?> nameTaken(value: T) = take(value!!)
fun <T : Name?> nameReturned(value: T): Any = value!!

fun <T : Num?> numberInAList(value: T): List<Any> {
    val list = listOf(value!!)
    return list
}
fun <T : Num?> numberTaken(value: T) = take(value!!)

fun <T : Anything?> anythingInAList(value: T): List<Any> {
    val list = listOf(value!!)
    return list
}
fun <T : Anything?> anythingTaken(value: T) = take(value!!)

fun box(): String {
    val name = Name("a")
    val names = "${nameInAList(name)} ${sameName(name)} ${nameTaken(name)} ${nameReturned(name)}"
    if (names != "[Name(text=a)] Name(text=a) Name(text=a) Name(text=a)") return names
    val numbers = "${numberInAList(Num(1))} ${numberTaken(Num(2))}"
    if (numbers != "[Num(number=1)] Num(number=2)") return numbers
    val anything = "${anythingInAList(Anything(3))} ${anythingTaken(Anything(4))}"
    if (anything != "[Anything(value=3)] Anything(value=4)") return anything
    return if (nameInAList(name)[0] == name) "OK" else "not equal"
}
