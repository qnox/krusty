// LANGUAGE: +NameBasedDestructuring +EnableNameBasedDestructuringShortForm
object Constants {
    const val number: Int = 7
    const val text: String = "const"
    val plain: String = "plain"
}

class Holder {
    companion object {
        const val flag: Boolean = true
    }
    val member: Int = 3
}

var evaluations = 0

fun constants(): Constants {
    evaluations++
    return Constants
}

fun box(): String {
    (val number, val text, val plain) = constants()
    (val seven = number) = Constants
    (val flag) = Holder.Companion
    val (member) = Holder()
    if (number != 7 || text != "const" || plain != "plain") return "FAIL: $number $text $plain"
    if (seven != 7 || !flag || member != 3) return "FAIL: $seven $flag $member"
    for ((val number) in listOf(Constants, Constants)) {
        if (number != 7) return "FAIL: loop $number"
    }
    val lambda = { (val text) : Constants -> text }
    if (lambda(Constants) != "const") return "FAIL: lambda"
    return if (evaluations == 1) "OK" else "FAIL: evaluations $evaluations"
}
