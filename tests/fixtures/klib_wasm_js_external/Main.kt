import fixture.host.narrowNumbers
import fixture.host.send
import fixture.host.sendFromExports
import fixture.host.sendPulse

fun main() {
    val passed = send() == 7 && sendFromExports() == 8 && narrowNumbers() && sendPulse() == 42
    println(if (passed) "OK" else "FAIL")
}
