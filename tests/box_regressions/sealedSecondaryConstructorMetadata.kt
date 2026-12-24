sealed class Shape(val sides: Int) {
    constructor(a: Int, b: Int) : this(a + b)
    private constructor(text: String) : this(text.length)
}

class Square : Shape(4)
class Pair2 : Shape(1, 3)

sealed class Open {
    protected constructor(code: Int)
    constructor()
}

class Leaf : Open()

fun box(): String = if (Square().sides == 4 && Pair2().sides == 4 && Leaf() is Open) "OK" else "fail"
