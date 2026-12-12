import fixture.host.send

fun main() {
    println(if (send() == 7) "OK" else "FAIL")
}
