class Holder {
    companion object {
        val value: Int = error("class companion")
    }
}

interface Contract {
    companion object {
        val value: Int = error("interface companion")
    }
}

open class Base {
    companion object {
        val value: Int = error("superclass companion")
    }
}

class Derived : Base()

fun read(value: () -> Any?): String = try {
    value().let { if (it is Int) it.toString() else "built" }
} catch (failure: Throwable) {
    val cause = failure.cause?.message
    val text = failure::class.simpleName + ":" + failure.message
    if (cause != null && failure::class.simpleName == "ExceptionInInitializerError") "$text:$cause" else text
}

fun box(): String =
    listOf(
        read { Holder.value },
        read { Holder.value },
        read { Holder() },
        read { Contract.value },
        read { Contract.value },
        read { Base.value },
        read { Derived() },
    ).joinToString("|")
