// An `also` on a value class in a constructor or a static initializer keeps its saved receiver
// in the form the slot is declared with, as in a function body.
var log = ""

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

class Property {
    val count = Count(1).also { log += "p$it;" }
}

class Block {
    val count: Count

    init {
        count = Count(2).also { log += "b$it;" }
        Count(3).also { log += "d$it;" }
    }
}

object Single {
    val count = Count(4).also { log += "o$it;" }
}

class Holder {
    companion object {
        val count = Count(5).also { log += "c$it;" }
    }
}

val top = Count(6).also { log += "t$it;" }

open class Base(val count: Count)

class Delegating : Base(Count(7).also { log += "s$it;" })

class Secondary {
    val count: Count

    constructor() {
        count = Count(8).also { log += "x$it;" }
    }
}

fun box(): String {
    if (top != Count(6)) return "top: $log"
    if (Property().count != Count(1)) return "property: $log"
    if (Block().count != Count(2)) return "init: $log"
    if (Single.count != Count(4)) return "object: $log"
    if (Holder.count != Count(5)) return "companion: $log"
    if (Delegating().count != Count(7)) return "superclass argument: $log"
    if (Secondary().count != Count(8)) return "secondary constructor: $log"
    val expected = "tCount(raw=6);pCount(raw=1);bCount(raw=2);dCount(raw=3);oCount(raw=4);" +
        "cCount(raw=5);sCount(raw=7);xCount(raw=8);"
    return if (log == expected) "OK" else "log: $log"
}
