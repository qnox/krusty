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

class Taken @Deprecated("old constructor") constructor(@java.lang.Deprecated size: Int) {
    val doubled: Int = size + size
}

fun scaled(@java.lang.Deprecated(since = "1") by: Int): Int = by

class Stored(@java.lang.Deprecated val both: Int, @field:java.lang.Deprecated val fielded: Int) {
    @get:JvmName("named")
    val renamed: Int = 2

    @Transient var skipped: Int = 4
}

@Deprecated("top level") val topLevel: Int = 1

@Throws(java.io.IOException::class)
@Suppress
fun thrown(): Int = 1

@Deprecated("moved", ReplaceWith("legacy()"), DeprecationLevel.WARNING)
fun older(): Int = 3

fun stored(): Int = Stored(1, 2).both + Stored(1, 2).fielded + Stored(1, 2).renamed + topLevel

fun shown(): String = "${stored()} ${Old(3).size} ${Holder().member()} ${legacy()} ${original()} ${Taken(2).doubled} ${scaled(5)}"

fun box(): String {
    val text = shown()
    return try {
        assert(text.length == 0)
        "no failure"
    } catch (failure: AssertionError) {
        text + "\n" + failure.message
    }
}
