interface Reply<B>

interface MutableReply<B> : Reply<B>

class Replies {
    fun <T> created(body: T): MutableReply<T> = object : MutableReply<T> {}

    fun <T> failed(body: T): MutableReply<T> = object : MutableReply<T> {}
}

fun reply(replies: Replies, fail: Boolean): Reply<Any> =
    try {
        if (fail) throw IllegalStateException()
        replies.created(1)
    } catch (e: IllegalStateException) {
        replies.failed("failed")
    } catch (e: IllegalArgumentException) {
        replies.failed(2)
    }

fun withFinally(replies: Replies): Reply<Any> =
    try {
        replies.created(1)
    } finally {
        replies.failed(0)
    }

fun box(): String {
    val replies = Replies()
    if (reply(replies, false) !is MutableReply<*>) return "Fail body"
    if (reply(replies, true) !is MutableReply<*>) return "Fail catch"
    if (withFinally(replies) !is MutableReply<*>) return "Fail finally"
    return "OK"
}
