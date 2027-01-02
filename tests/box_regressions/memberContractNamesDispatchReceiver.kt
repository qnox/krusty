import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.contract

sealed class Either<out A, out B> {
    class Left<A>(val value: A) : Either<A, Nothing>()
    class Right<B>(val value: B) : Either<Nothing, B>()

    @OptIn(ExperimentalContracts::class)
    fun isLeft(): Boolean {
        contract {
            returns(true) implies (this@Either is Left<A>)
            returns(false) implies (this@Either is Right<B>)
        }
        return this is Left<A>
    }

    fun describe(): String =
        if (isLeft()) "left " + (this as Left<A>).value else "right"
}

fun box(): String {
    val e: Either<Int, String> = Either.Left(41)
    if (e.isLeft()) {
        if (e.value.toString() != "41") return "fail left value"
    } else {
        return "fail left branch"
    }
    val r: Either<Int, String> = Either.Right("ok")
    if (r.isLeft()) return "fail right branch"
    if (r.value.toString() != "ok") return "fail right value"
    if (e.describe() != "left 41") return "fail describe: ${e.describe()}"
    return "OK"
}
