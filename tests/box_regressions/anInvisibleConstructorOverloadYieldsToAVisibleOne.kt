open class Wide
class Narrow : Wide()

class Chosen(val which: String) {
    constructor(w: Wide) : this("OK")
    private constructor(n: Narrow) : this("private")
}

fun box(): String = Chosen(Narrow()).which
