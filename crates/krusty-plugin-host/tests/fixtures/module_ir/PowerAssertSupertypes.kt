package powerassert

fun myAssert(cond: Boolean, msg: String) {
    if (!cond) {
        error(msg)
    }
}

fun myAssert(cond: Boolean) {
    myAssert(cond, "assertion failed")
}

interface Named {
    fun name(): String

    fun greeting(): String = "hi"
}

interface Loud : Named

class Person : Loud {
    override fun name(): String = "person"

    override fun toString(): String = "Person"
}

fun check(person: Person, expected: String) {
    myAssert(person.greeting() == expected)
}

fun checkBoth(loud: Loud, expected: String) {
    myAssert(loud.name() == expected)
}

fun box(): String {
    var result = ""
    try {
        check(Person(), "yo")
    } catch (e: Throwable) {
        result = "$result[1:${e.message}]"
    }
    try {
        checkBoth(Person(), "nobody")
    } catch (e: Throwable) {
        result = "$result[2:${e.message}]"
    }
    return result
}
