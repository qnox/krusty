package annotated

@Deprecated("old shape")
class Old(val size: Int)

@Deprecated(message = "use legacy")
fun legacy(): Int = 1

@JvmName("renamed")
fun original(): Int = 2

@java.lang.Deprecated
fun marked(): Int = 3

@Deprecated("no constructor written")
internal class Plain

class Holder {
    @Deprecated("member")
    fun member(): String = "m"
}

class Taken @Deprecated("old constructor") constructor(@java.lang.Deprecated size: Int)

fun scaled(@java.lang.Deprecated(since = "1") by: Int, plain: Int): Int = by

class Sizer(@java.lang.Deprecated(forRemoval = true) size: Int) {
    fun sized(@java.lang.Deprecated by: Int): Int = by
}
