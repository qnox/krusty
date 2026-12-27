// MODULE: lib
// FILE: Library.kt
package fixture

private class Failure private constructor(val message: String) {
    constructor(name: String, scope: Int) : this("$name in scope $scope")
    constructor(name: Int) : this("$name here")
    constructor(name: String, scope: String, extra: Int) : this("$name$scope", extra + 2)
}

fun described(name: String, scope: Int): String = Failure(name, scope).message

fun describedHere(name: Int): String = Failure(name).message

fun describedThrough(name: String, scope: String): String = Failure(name, scope, 1).message

// MODULE: main(lib)
// FILE: Main.kt
import fixture.*

fun box(): String {
    if (described("a", 3) != "a in scope 3") return "scoped"
    if (describedHere(7) != "7 here") return "here"
    if (describedThrough("c", "xy") != "cxy in scope 3") return "through"
    return "OK"
}
