class CopiedElement
class CopiedHolder(val first: String, val second: Array<CopiedElement>)
inline fun copiedHolder(): CopiedHolder =
    CopiedHolder(second = arrayOf(CopiedElement()), first = "OK")
fun box(): String {
    val value = copiedHolder()
    return if (value.first == "OK" && value.second.size == 1) "OK" else "bad"
}
