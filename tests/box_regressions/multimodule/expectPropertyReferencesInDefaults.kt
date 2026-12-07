// LANGUAGE: +MultiPlatformProjects

// MODULE: common
// FILE: common.kt
import kotlin.reflect.KMutableProperty0

expect class Letter {
    var value: String
    fun read(get: () -> String = this::value): String
    fun update(reference: KMutableProperty0<String> = this::value): String
}

// MODULE: platform()()(common)
// FILE: platform.kt
import kotlin.reflect.KMutableProperty0

actual class Letter {
    actual var value = "O"
    actual fun read(get: () -> String): String = get()
    actual fun update(reference: KMutableProperty0<String>): String {
        if (reference.name != "value") return "wrong name"
        reference.set("K")
        return reference.get()
    }
}

fun box(): String {
    val letter = Letter()
    val result = letter.read() + letter.update()
    return if (letter.value == "K") result else "wrong storage"
}
