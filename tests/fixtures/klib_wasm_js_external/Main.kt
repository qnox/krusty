import fixture.host.send
import fixture.host.sendFromExports
import fixture.host.sendPulse

fun main() {
    println(if (send() == 7 && sendFromExports() == 8 && sendPulse() == 42) "OK" else "FAIL")
}
