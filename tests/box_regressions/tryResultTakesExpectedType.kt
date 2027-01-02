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

open class P

class C1 : P()

class C2 : P()

fun mk(): C1 = C1()

fun use(p: P) = p

fun a9(): P = use(try { mk() } catch (e: Exception) { mk() })

fun b1(b: Boolean): P = if (b) try { mk() } catch (e: Exception) { mk() } else C2()

fun b2(b: Boolean): P = when {
    b -> try { mk() } catch (e: Exception) { mk() }
    else -> C2()
}

fun b5(m: MutableMap<Int, P>) {
    m[1] = try { mk() } catch (e: Exception) { mk() }
}

fun elvisTry(p: P?): P = p ?: try { mk() } catch (e: Exception) { mk() }

fun c2(q: P?): P = use(q ?: try { mk() } catch (e: Exception) { mk() })

fun runTry(): P = run { try { mk() } catch (e: Exception) { mk() } }

fun elvisInRun(q: P?): P = run { q ?: try { mk() } catch (e: Exception) { mk() } }

fun elvisChain(p: P?, q: P?): P = p ?: (q ?: try { mk() } catch (e: Exception) { mk() })

fun elvisNoExpected(p: P?) = p ?: try { mk() } catch (e: Exception) { mk() }

fun valInRun(): P = run { val x: P = try { mk() } catch (e: Exception) { mk() }; x }

fun lambdaTry(): () -> P = { try { mk() } catch (e: Exception) { mk() } }

fun box(): String {
    val replies = Replies()
    if (reply(replies, false) !is MutableReply<*>) return "Fail body"
    if (reply(replies, true) !is MutableReply<*>) return "Fail catch"
    if (withFinally(replies) !is MutableReply<*>) return "Fail finally"
    if (a9() !is C1) return "Fail a9"
    if (b1(true) !is C1 || b1(false) !is C2) return "Fail b1"
    if (b2(true) !is C1 || b2(false) !is C2) return "Fail b2"
    val m = mutableMapOf<Int, P>()
    b5(m)
    if (m[1] !is C1) return "Fail b5"
    if (elvisTry(null) !is C1) return "Fail elvisTry"
    if (c2(null) !is C1) return "Fail c2"
    if (runTry() !is C1) return "Fail runTry"
    if (elvisInRun(null) !is C1) return "Fail elvisInRun"
    if (elvisChain(null, null) !is C1) return "Fail elvisChain"
    if (elvisNoExpected(null) !is C1) return "Fail elvisNoExpected"
    if (valInRun() !is C1) return "Fail valInRun"
    if (use(lambdaTry()()) !is C1) return "Fail lambdaTry"
    return "OK"
}
