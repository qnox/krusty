import fixture.unbound.viaReference

fun main() {
    check(viaReference() == "base")
    println("OK")
}
