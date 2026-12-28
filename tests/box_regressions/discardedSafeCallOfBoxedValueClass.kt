OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapped(val value: Any?)

class Recorder {
    var seen = 0

    fun note(owner: String?) {
        owner?.let {
            seen += it.length
            Count(it.length)
        }
    }

    fun noteWrapped(owner: String?) {
        if (seen >= 0) {
            owner?.let { Wrapped(it) }
        }
    }

    fun noteResult(owner: String?) {
        owner?.let {
            runCatching { seen += it.length }
        }
    }

    fun used(owner: String?): Any? {
        val boxed = owner?.let { Count(it.length) }
        return boxed
    }

    fun usedResult(owner: String?): Any? = owner?.let { Result.success(it.length) }
}

fun box(): String {
    val recorder = Recorder()
    recorder.note("ab")
    recorder.note(null)
    recorder.noteWrapped("abc")
    recorder.noteResult("abcd")
    if (recorder.seen != 6) return "seen " + recorder.seen
    if (recorder.used("abc") != Count(3)) return "used"
    if (recorder.used(null) != null) return "used null"
    if (recorder.usedResult("ab") != Result.success(2)) return "result"
    if (recorder.usedResult(null) != null) return "result null"
    return "OK"
}
