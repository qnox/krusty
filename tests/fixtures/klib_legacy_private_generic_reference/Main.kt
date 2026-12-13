import fixture.genericreference.Segment
import fixture.genericreference.segmentFactory

fun main() {
    val strings = segmentFactory<String>()
    val nullable = segmentFactory<String?>()
    val first = strings(11L, Segment(1L, "alpha"))
    val second = nullable(22L, Segment(2L, null))
    check(first.id == 11L && first.value == "alpha")
    check(second.id == 22L && second.value == null)
    println("OK")
}
