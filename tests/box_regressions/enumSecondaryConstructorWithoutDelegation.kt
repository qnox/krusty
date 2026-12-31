// An enum class with no primary constructor: its secondary constructors write no `this(…)`, so
// each initializes `kotlin.Enum` itself and runs the class's initializers.

var log = ""

enum class Color {
    RED,
    GREEN(5) {
        override fun describe() = "green$shade"
    },
    BLUE("abc"),
    BLACK() {
        override fun describe() = "black$shade"
    };

    var shade: Int = 0

    init {
        log += "$name$ordinal;"
    }

    constructor() {
        log += "none $name;"
    }

    constructor(value: Int) {
        shade = value
        log += "int $name $ordinal;"
    }

    constructor(text: String) : this(text.length) {
        log += "text $name;"
    }

    open fun describe() = "$name$shade"
}

fun box(): String {
    val described = Color.values().joinToString(",") { it.describe() }
    if (described != "RED0,green5,BLUE3,black0") return "fail values: $described"
    val expected = "RED0;none RED;GREEN1;int GREEN 1;BLUE2;int BLUE 2;text BLUE;BLACK3;none BLACK;"
    if (log != expected) return "fail order: $log"
    return "OK"
}
