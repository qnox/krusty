package supertypes

interface Named {
    fun name(): String

    fun greeting(): String = "hi"
}

interface Tagged : Named

interface Ordered : Comparable<Ordered>, Runnable

interface Loud : Named {
    override fun greeting(): String = "HI"
}

class Person(val id: Int) : Named {
    override fun name(): String = "person"

    override fun toString(): String = "Person"
}

open class Counter : Tagged, Runnable {
    override fun name(): String = "counter"

    final override fun greeting(): String = "yo"

    override fun run() {}
}

object Silent : Loud {
    override fun name(): String = "silent"

    override fun hashCode(): Int = 0
}

fun describe(person: Person, tagged: Tagged, counter: Counter): String =
    person.greeting() + tagged.name() + counter.greeting()

fun upcast(person: Person): Named = person

interface Left {
    fun mark(): String = "left"
}

interface Right : Left

interface Both : Right, Left

fun inherited(both: Both, silent: Silent, ordered: Ordered): String {
    ordered.run()
    return both.mark() + silent.greeting() + silent.toString() + silent.hashCode()
}

interface Indexed {
    operator fun get(index: Int): Int

    infix fun at(index: Int): Int = index
}

class Squares : Indexed {
    override fun get(index: Int): Int = index * index

    override fun at(index: Int): Int = index
}
