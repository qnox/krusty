class Producing : (() -> String) {
    override fun invoke(): String = "produced"
}

class Echo : (((String) -> String)), Marker {
    override fun invoke(p1: String): String = p1
}

interface Marker

fun box(): String {
    if (Producing()() != "produced") return "fail producing"
    val echo: (String) -> String = Echo()
    return echo("OK")
}
