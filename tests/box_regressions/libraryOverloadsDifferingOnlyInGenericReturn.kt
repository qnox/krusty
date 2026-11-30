// Two library overloads share every erased parameter and differ only in a generic return
// (`T` and `MutableBox<T>`), so one metadata function must be paired with each JVM method by that
// return. A named argument that only one declares, and a default only one has, must still reach it.
// MODULE: lib
interface Saver<Original, Saveable : Any>

class MutableBox<T>(var value: T)

fun <T : Any> remember(saver: Saver<T, out Any>, key: String = "plain", init: () -> T): T = init()

fun <T> remember(stateSaver: Saver<T, out Any>, key: String = "state", init: () -> MutableBox<T>): MutableBox<T> =
    init()

// MODULE: main(lib)
class Texts : Saver<String, Any>

class Wrapper<T : Enum<T>>(val items: List<T>)

class WrapperSaver<T : Enum<T>> : Saver<Wrapper<T>, Any>

enum class Color { RED }

fun <T : Enum<T>> restore(saver: Saver<Wrapper<T>, Any>, items: List<T>): Wrapper<T> =
    remember(saver = saver) { Wrapper(items) }

fun box(): String {
    val plain = remember(saver = Texts()) { "O" }
    val state = remember(stateSaver = Texts()) { MutableBox("K") }
    val wrapper = restore(WrapperSaver<Color>(), listOf(Color.RED))
    return if (wrapper.items.size == 1) plain + state.value else "fail"
}
