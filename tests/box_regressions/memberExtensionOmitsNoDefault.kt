// Declaration specificity compares the parameters the call's arguments map to, so a member
// extension that omits a default does not stay a tied candidate beside one that omits none: kotlinc
// selects the overload that needs no default, and a vararg takes part through its element.
class Box

class Host {
    fun Box.f(x: Int): String = "plain"
    fun Box.f(x: Int, y: Int = 0): String = "default"

    fun Box.g(vararg xs: Int): String = "vararg"
    fun Box.g(x: Int, y: Int = 0): String = "default"

    fun run(b: Box): String {
        if (b.f(1) != "plain") return "f:" + b.f(1)
        if (b.g(1) != "default") return "g:" + b.g(1)
        return "OK"
    }
}

fun box(): String = Host().run(Box())
