package secondary

class Sized(val width: Int, val height: Int) {
    constructor(side: Int) : this(side, side)

    constructor(width: Int, label: String = "x$width") : this(width, width + 1) {
        val text = label + width
    }

    private constructor() : this(0)

    @Deprecated("no")
    internal constructor(flag: Boolean) : this(1)
}

class Plain {
    var name: String = ""
    var count: Int = 1

    constructor(name: String) {
        this.name = name
    }

    constructor(first: Int) : super() {
        name = "n$first"
        count = first
    }

    constructor(flag: Boolean) : this(1)
}

fun built(): Sized = Sized(2)

fun named(): Plain = Plain("a")
