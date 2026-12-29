var runs = 0

object Broken {
    init {
        runs++
    }

    var early = 5
    val value: Int = error("initializer")
}

open class Failing {
    init {
        runs++
        if (runs > 0) error("superclass initializer")
    }
}

object Derived : Failing() {
    var late = 7
}

fun read(value: () -> Int): String = try { value().toString() } catch (failure: Throwable) { "failed" }

fun box(): String =
    listOf(
        read { Broken.value },
        read { Broken.value },
        read { Broken.early },
        read { Derived.late },
        read { Derived.late },
    ).joinToString()
