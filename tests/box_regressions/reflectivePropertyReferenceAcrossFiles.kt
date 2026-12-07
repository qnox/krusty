// FILE: use.kt
fun box(): String {
    val letter = Letter("unused")
    val local = letter::part
    if (local != propertyInDeclaringFile(letter)) return "reference equality"
    local.set("K")
    if (letter.part != "K") return "setter"
    if (Letter::part.get(letter) != "K") return "unbound getter"
    if (Letter::extension.get(letter) != "K") return "extension getter"
    return ::prefix.get() + local.get()
}

// FILE: declaration.kt
import kotlin.reflect.KMutableProperty0

class Letter(var part: String)
val Letter.extension: String get() = part
val prefix = "O"

fun propertyInDeclaringFile(letter: Letter): KMutableProperty0<String> = letter::part
