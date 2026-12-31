// `this.p = v` initializes a `val` like `p = v` does, so later reads through the same instance see
// the assigned value's type.

class Token(val text: String)

fun use(token: Token): String = token.text

class Holder(source: Token?) {
    val manager: Token?
    val other: Token?
    val third: Token?
    var result: String

    init {
        if (source != null) {
            this.manager = source
            result = use(manager)
        } else {
            this.manager = Token("b")
            result = use(this.manager)
        }
        other = Token("c")
        result += use(this.other)
        this.third = Token("d")
        result += use(this.third) + use(third)
    }
}

class Secondary {
    val manager: Token?
    val result: String

    constructor(source: Token) {
        this.manager = source
        result = use(manager)
    }
}

fun box(): String {
    val present = Holder(Token("a")).result
    val absent = Holder(null).result
    val secondary = Secondary(Token("e")).result
    return if (present == "acdd" && absent == "bcdd" && secondary == "e") {
        "OK"
    } else {
        "$present $absent $secondary"
    }
}
