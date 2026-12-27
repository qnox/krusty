// WITH_STDLIB
import kotlin.coroutines.*

OPTIONAL_JVM_INLINE_ANNOTATION
value class Id(val v: String)

class Holder(val id: Id)

fun resultGuard(make: () -> Result<String>, early: Boolean): Result<String> {
    if (early) return make()
    return Result.success("late")
}

fun resultNullable(make: (() -> Result<String>)?): Result<String> {
    if (make != null) return make()
    return Result.success("none")
}

fun idGuard(holder: Holder?, early: Boolean): Id {
    if (early) return holder?.id!!
    return Id("late")
}

suspend fun resultSuspend(make: () -> Result<String>, early: Boolean): Result<String> {
    if (early) return make()
    return Result.success("late")
}

suspend fun idSuspend(make: () -> Id, early: Boolean): Id {
    if (early) return make()
    return Id("late")
}

fun <T> complete(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    if (resultGuard({ Result.success("a") }, true).getOrThrow() != "a") return "1"
    if (resultNullable({ Result.success("b") }).getOrThrow() != "b") return "2"
    if (idGuard(Holder(Id("c")), true).v != "c") return "3"
    return complete {
        if (resultSuspend({ Result.success("d") }, true).getOrThrow() != "d") "4"
        else if (idSuspend({ Id("e") }, true).v != "e") "5"
        else "OK"
    }
}
