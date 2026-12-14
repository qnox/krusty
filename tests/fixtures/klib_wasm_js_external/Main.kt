import fixture.host.narrowNumbers
import fixture.host.send
import fixture.host.sendFromExports

fun main() {
    println(if (send() == 7 && sendFromExports() == 8 && narrowNumbers()) "OK" else "FAIL")
}
