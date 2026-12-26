// WITH_STDLIB
import kotlin.coroutines.*

interface Id

class Holder {
    var fromInit: String = ""

    init {
        class InInit : Id
        val missing: Id? = null
        try {
            missing as InInit
        } catch (e: NullPointerException) {
            fromInit = e.message!!
        }
    }

    fun inLambda(): String {
        val cast = { x: Id? ->
            class InLambda : Id
            x as InLambda
        }
        try {
            cast(null)
        } catch (e: NullPointerException) {
            return e.message!!
        }
        return "no exception"
    }

    fun inSuspendLambda(): String {
        var message = "no exception"
        val body: suspend () -> Unit = {
            class InSuspend : Id
            val missing: Id? = null
            try {
                missing as InSuspend
            } catch (e: NullPointerException) {
                message = e.message!!
            }
        }
        body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
        return message
    }
}

fun box(): String {
    val holder = Holder()
    val prefix = "null cannot be cast to non-null type <root>.Holder."
    if (holder.fromInit != prefix + "InInit") return "init: " + holder.fromInit
    if (holder.inLambda() != prefix + "inLambda\$lambda\$0.InLambda") return "lambda: " + holder.inLambda()
    if (holder.inSuspendLambda() != prefix + "inSuspendLambda.<no name provided>.invokeSuspend.InSuspend") {
        return "suspend lambda: " + holder.inSuspendLambda()
    }
    return "OK"
}
