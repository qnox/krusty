import fixture.copydefaults.Record
import fixture.copydefaults.copyFully
import fixture.copydefaults.copyKey
import fixture.copydefaults.copyOffset

fun main() {
    val first = Record(3, "left", null)
    val second = Record(9, null, 2)
    val keyed = copyKey(first, 7)
    check(keyed !== first)
    check(keyed.key == 7 && keyed.label == "left" && keyed.offset == null)
    val moved = copyOffset(second, 5)
    check(moved !== second)
    check(moved.key == 9 && moved.label == null && moved.offset == 5)
    val supplied = copyFully(first, 21, "right", 17)
    check(supplied.key == 21 && supplied.label == "right" && supplied.offset == 17)
    println("OK")
}
