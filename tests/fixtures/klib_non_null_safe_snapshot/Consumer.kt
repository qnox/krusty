import fixture.smartcastsafe.smartCastCall
import fixture.smartcastsafe.smartCastLength
import fixture.smartcastsafe.smartCastNot

fun main() {
    check(smartCastLength(null) == null)
    check(smartCastLength("text") == 4)
    check(smartCastNot(null) == null)
    check(smartCastNot(false) == true)
    check(smartCastNot(true) == false)
    var calls = 0
    check(smartCastCall(null) == null)
    check(smartCastCall { calls++; "once" } == "once")
    check(calls == 1)
    println("OK")
}
