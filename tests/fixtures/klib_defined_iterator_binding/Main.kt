import fixture.iteratorloop.read
import fixture.iteratorloop.readWithExtension

fun main() {
    check(read(0) == 0)
    check(read(3) == 133)
    check(read(7) == 1345)
    check(readWithExtension(0) == 0)
    check(readWithExtension(3) == 123)
    println("OK")
}
