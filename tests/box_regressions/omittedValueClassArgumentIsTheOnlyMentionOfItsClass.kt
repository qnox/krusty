// WITH_STDLIB
// The superclass call is the file's only mention of the value class it leaves to its default; the
// call still passes the zero of the class's carrier.
// MODULE: lib
// FILE: lib.kt
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

abstract class Loader(val name: String = "n", private val timeout: Duration = 4.seconds) {
    fun shown(): String = "$name $timeout"
}

// MODULE: main(lib)
// FILE: main.kt
class Plain : Loader()

class Secondary : Loader {
    constructor() : super()
}

fun box(): String {
    val result = "${Plain().shown()} ${Secondary().shown()}"
    return if (result == "n 4s n 4s") "OK" else result
}
