package powerassert

@Deprecated("old shape")
class Old(val size: Int)

class Holder {
    @Deprecated("member")
    fun member(): String = "m"
}

@Deprecated(message = "use something else")
fun legacy(): Int = 1

@JvmName("renamed")
fun original(): Int = 2

fun shown(): String = "${Old(3).size} ${Holder().member()} ${legacy()} ${original()}"

fun box(): String {
    val text = shown()
    return try {
        assert(text.length == 0)
        "no failure"
    } catch (failure: AssertionError) {
        text + "\n" + failure.message
    }
}
