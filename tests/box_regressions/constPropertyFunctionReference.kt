import kotlin.reflect.KProperty0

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
    val property: KProperty0<Int> = Constants::number
    val actual = fromObject() + fromValue() + fromCompanion() + property.get()
    if (actual != "1494") return "FAIL: $actual"
    return if (evaluations == 1) "OK" else "FAIL: evaluations $evaluations"
}
