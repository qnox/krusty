val baseUi = 10u
val baseUl = 100UL

fun box(): String {
    var sumUi = 0u
    for (i in baseUi + 1u until baseUi + 4u) {
        sumUi += i
    }
    if (sumUi != 36u) return "fail until: $sumUi"

    var sumUl = 0UL
    for (i in baseUl + 4UL downTo baseUl + 1UL) {
        sumUl += i
    }
    if (sumUl != 410UL) return "fail downTo: $sumUl"

    var sumUiRange = 0u
    for (i in baseUi - 1u..baseUi + 1u) {
        sumUiRange += i
    }
    if (sumUiRange != 30u) return "fail ui range: $sumUiRange"

    var sumUlRange = 0UL
    for (i in baseUl - 2UL..baseUl) {
        sumUlRange += i
    }
    if (sumUlRange != 297UL) return "fail ul range: $sumUlRange"

    return "OK"
}
