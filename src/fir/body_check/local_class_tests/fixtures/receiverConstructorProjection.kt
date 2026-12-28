// WITH_STDLIB

class Recipe(
    val servings: Int,
    val steps: Recipe.() -> Unit
)

fun box(): String {
    Recipe(
        2,
        {
            class Portion {
                val size = servings
            }
            class Table {
                val portions: List<Portion> = (1..3).map { Portion() }
            }
        }
    )

    return "OK"
}
