object Constants {
    const val text: String = "1"
    const val number: Int = 4
}

class Holder {
    companion object {
        const val wide: Long = 9L
    }
}

var evaluations = 0

fun constants(): Constants {
    evaluations++
    return Constants
}

fun box(): String {
    val fromObject: () -> String = Constants::text
    val fromValue: () -> Int = constants()::number
    val fromCompanion: () -> Long = (Holder)::wide
    val actual = fromObject() + fromValue() + fromCompanion()
    if (actual != "149") return "FAIL: $actual"
    return if (evaluations == 1) "OK" else "FAIL: evaluations $evaluations"
}
