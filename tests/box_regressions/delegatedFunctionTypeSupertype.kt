class Recording(f: (String) -> Unit) : (String) -> Unit by f

class Producing(f: () -> String) : () -> String by f

object Doubling : (Int) -> Int by { it * 2 }

fun box(): String {
    var recorded = "nothing"
    val recording: (String) -> Unit = Recording { recorded = it }
    recording("seen")
    if (recorded != "seen") return "fail recording: $recorded"
    if (Producing { "produced" }() != "produced") return "fail producing"
    if (Doubling(21) != 42) return "fail object"
    return "OK"
}
