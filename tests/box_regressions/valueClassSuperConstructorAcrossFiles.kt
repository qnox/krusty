// A constructor that takes a value class is hidden behind its marker accessor, which a subclass in
// another file calls too: from a class header, an object expression, and a secondary `super(…)`
// selecting a primary or a secondary constructor.

// FILE: base.kt

OPTIONAL_JVM_INLINE_ANNOTATION
value class V(val i: Int)

open class Val(val v: V)

open class Sec {
    var got: V = V(0)

    constructor(v: V) {
        got = v
    }
}

// Every delegation again from the declaring file.
class SameHeader : Val(V(1))

class SameSecondary : Sec {
    constructor() : super(V(2))
}

// FILE: use.kt

class Header : Val(V(3))

class Secondary : Sec {
    constructor() : super(V(4))
}

class SecondaryToPrimary : Val {
    constructor() : super(V(5))
}

fun box(): String {
    val anonymous = object : Val(V(6)) {}
    val got = "${SameHeader().v.i}${SameSecondary().got.i}${Header().v.i}${Secondary().got.i}" +
        "${SecondaryToPrimary().v.i}${anonymous.v.i}"
    return if (got == "123456") "OK" else got
}
