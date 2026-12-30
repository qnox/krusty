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
