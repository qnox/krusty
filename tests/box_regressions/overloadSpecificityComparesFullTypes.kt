import kotlin.jvm.JvmName

@JvmName("pickAny") fun pick(x: List<Any>) = "any"
@JvmName("pickString") fun pick(x: List<String>) = "string"

fun nullable(x: Int?) = "nullable"
fun nullable(x: Int) = "plain"

fun projected(x: Array<out Any>) = "out-any"
fun projected(x: Array<out String>) = "out-string"

fun box(): String {
    val strings = listOf("a")
    if (pick(strings) != "string") return "FAIL pick ${pick(strings)}"
    if (nullable(1) != "plain") return "FAIL plain ${nullable(1)}"
    val maybe: Int? = 1
    if (nullable(maybe) != "nullable") return "FAIL nullable ${nullable(maybe)}"
    val array = arrayOf("a")
    if (projected(array) != "out-string") return "FAIL projected ${projected(array)}"
    return "OK"
}
