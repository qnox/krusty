class Kitchen(val servings: Int)

fun <R> Kitchen.plan(block: Kitchen.() -> R): R = block()

fun box(): String {
    val planned = Kitchen(4).plan {
        class Portion {
            val share = 100 / servings
        }
        class Menu {
            val portion: () -> Portion = { Portion() }
        }
        servings
    }
    return if (planned == 4) "OK" else "Fail: $planned"
}
