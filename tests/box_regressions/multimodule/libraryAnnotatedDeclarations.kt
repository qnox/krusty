// A library whose top-level and member properties and functions carry annotations with string and
// vararg-string arguments, some omitting defaulted elements, read by a program linked against its
// KLIB.
// MODULE: lib
// FILE: Annotated.kt
package fixture

@Suppress("UNUSED_VARIABLE")
val answer: Int = 42

@get:Suppress("UNUSED_PARAMETER")
val viaGetter: Int = 7

@set:Suppress("UNUSED_PARAMETER")
var viaSetter: Int = 3

@field:Suppress("UNUSED_VARIABLE")
var viaField: Int = 5

@setparam:Suppress("UNUSED_PARAMETER")
var viaParameter: Int = 8

@Suppress("A", "B")
fun twice(value: Int): Int = value * 2

@Suppress
fun plain(): String = "plain"

@Deprecated("kept for the program")
fun retired(): String = "retired"

@Deprecated("kept with a level", level = DeprecationLevel.WARNING)
fun levelled(): String = "levelled"

@Deprecated("moved", ReplaceWith("levelled()"), DeprecationLevel.WARNING)
fun relocated(): String = "relocated"

@OptIn(ExperimentalStdlibApi::class, ExperimentalUnsignedTypes::class)
fun checked(): String = "checked"

@Suppress("UNUSED")
class Marked(val tag: String)

@Deprecated("retired class", level = DeprecationLevel.WARNING)
class Retired {
    fun name(): String = "retired"
}

class Holder(base: Int) {
    @Suppress("UNUSED")
    val size: Int = base + 1

    @field:Suppress("UNUSED")
    @get:Suppress("UNUSED_PARAMETER")
    @set:Suppress("UNUSED_PARAMETER")
    @setparam:Suppress("UNUSED")
    var level: Int = base + 1

    @get:Suppress("UNUSED")
    val derived: Int
        get() = size * 2

    @get:Deprecated("use derived", level = DeprecationLevel.WARNING)
    val doubled: Int
        get() = size * 2

    @Suppress("X", "Y", "Z")
    fun describe(): String = "holder" + size

    @Deprecated("old member")
    fun former(): String = "former"
}

// Getter-only members without a written getter: an abstract getter carrying a source-retained and a
// metadata-retained application, on an interface and on an abstract class.
interface Sized {
    @get:Suppress("UNUSED")
    val area: Int

    @get:Deprecated("area is preferred", level = DeprecationLevel.WARNING)
    val perimeter: Int
}

abstract class Shape {
    @get:Deprecated("sides are fixed", level = DeprecationLevel.WARNING)
    abstract val sides: Int
}

class Square(private val side: Int) : Shape(), Sized {
    override val area: Int get() = side * side
    override val perimeter: Int get() = side * 4
    override val sides: Int get() = 4
}

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (answer != 42) return "answer: $answer"
    if (twice(4) != 8) return "twice: ${twice(4)}"
    if (plain() != "plain") return "plain: ${plain()}"
    @Suppress("DEPRECATION")
    if (retired() != "retired") return "retired: ${retired()}"
    @Suppress("DEPRECATION")
    if (levelled() != "levelled") return "levelled"
    @Suppress("DEPRECATION")
    if (relocated() != "relocated") return "relocated"
    if (checked() != "checked") return "checked"
    if (viaGetter != 7) return "viaGetter"
    if (Marked("m").tag != "m") return "marked"
    if (@Suppress("DEPRECATION") Retired().name() != "retired") return "retired class"
    viaSetter = 4
    viaParameter = viaParameter + 1
    if (viaParameter != 9) return "viaParameter"
    viaField = viaField + 1
    if (viaField != 6) return "viaField"
    if (viaSetter != 4) return "viaSetter"
    val holder = Holder(2)
    if (holder.derived != 6) return "derived: ${holder.derived}"
    holder.level = holder.level + 1
    if (holder.level != 4) return "level"
    if (holder.size != 3) return "size: ${holder.size}"
    if (holder.describe() != "holder3") return "describe: ${holder.describe()}"
    @Suppress("DEPRECATION")
    if (holder.former() != "former") return "former: ${holder.former()}"
    @Suppress("DEPRECATION")
    if (holder.doubled != 6) return "doubled: ${holder.doubled}"
    val square = Square(3)
    val sized: Sized = square
    if (sized.area != 9) return "area: ${sized.area}"
    @Suppress("DEPRECATION")
    if (sized.perimeter != 12) return "perimeter: ${sized.perimeter}"
    val shape: Shape = square
    @Suppress("DEPRECATION")
    if (shape.sides != 4) return "sides: ${shape.sides}"
    return "OK"
}
