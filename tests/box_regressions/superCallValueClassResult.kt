// WITH_STDLIB
// A `super` call of a member that returns a value class hands back the carrier; one that returns a
// type parameter hands back the box.
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val value: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Maybe(val value: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Boxed(val value: Any)

open class Base {
    open fun boxed(): Boxed = Boxed("b")

    open fun name(): Name = Name("n")

    open fun count(): Count = Count(1)

    open fun maybe(): Maybe = Maybe(null)

    open fun absent(): Name? = null

    open fun <T> same(value: T): T = value

    open suspend fun later(): Name = Name("s")
}

open class Holder<T>(val held: T) {
    open fun get(): T = held
}

interface Named {
    fun own(): Name = Name("i")
}

class Derived : Base(), Named {
    override fun name(): Name = Name("override")

    override fun count(): Count = Count(2)

    override fun own(): Name = Name("override")

    fun names(): String {
        val kept: Name = super.name()
        return super.name().value + kept.value + super<Named>.own().value
    }

    fun counts(): Int = super.count().value + 1

    fun maybes(): String = "${super.maybe().value}${super.absent()?.value}"

    fun boxes(): String = "${super.boxed().value}"

    fun generic(): String = super.same(Name("g")).value

    suspend fun laters(): String = super.later().value
}

class Held : Holder<Name>(Name("h")) {
    override fun get(): Name = Name("override")

    fun read(): String = super.get().value
}

fun box(): String {
    var later = "fail"
    suspend { Derived().laters() }.startCoroutine(
        Continuation(EmptyCoroutineContext) { later = it.getOrThrow() }
    )
    val d = Derived()
    val got = "${d.names()} ${d.counts()} ${d.maybes()} ${d.generic()} $later ${Held().read()} ${d.boxes()}"
    return if (got == "nni 2 nullnull g s h b") "OK" else got
}
