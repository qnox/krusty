// A library class whose constructor delegates to a secondary constructor of its library
// superclass, which delegates on to the superclass's primary one (okio's EOFException and
// IOException). A consumer constructs the subclass.
// MODULE: lib
open class Failure(val reason: String?, val cause: Throwable?) {
    constructor(reason: String?) : this(reason, null)
    constructor() : this(null, null)
}

open class EndFailure(reason: String?) : Failure(reason) {
    constructor() : this(null)
}

// MODULE: main(lib)
fun box(): String {
    val named = EndFailure("end")
    if (named.reason != "end" || named.cause != null) return "named: ${named.reason}"
    val unnamed = EndFailure()
    if (unnamed.reason != null) return "unnamed: ${unnamed.reason}"
    val plain = Failure()
    if (plain.reason != null) return "plain: ${plain.reason}"
    return "OK"
}
