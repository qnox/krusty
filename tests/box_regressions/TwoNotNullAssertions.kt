// Two `!!` in one function answer as one each does.
fun joined(left: String?, right: String?): String = left!! + right!!

fun box(): String = joined("O", "K")
