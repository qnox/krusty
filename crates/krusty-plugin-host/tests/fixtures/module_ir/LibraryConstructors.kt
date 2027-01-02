package constructing

fun digits(): Regex = Regex("[0-9]+")

fun missing(reason: String): Throwable = NotImplementedError(reason)

fun unexplained(): Throwable = NotImplementedError()
