// `R` appears only in `T`'s declared bound, so the argument bound to `T` infers it, and a nested
// `R?` result keeps its nullability while the enclosing overload is chosen.

class Holder<R>(val value: R)

fun <T : ((A) -> R)?, R, A> nullableBlock(block: T, argument: A): R? = block?.invoke(argument)

fun <T : (A) -> R, R, A> block(block: T, argument: A): R? = block(argument)

fun <T : Holder<R>, R> held(holder: T): R? = holder.value

fun <T : Holder<R>, R> required(holder: T): R = holder.value

fun pick(value: Int): String = "Int"

fun pick(value: Any?): String = "Any"

fun box(): String {
    val length: (String) -> Int = { it.length }
    val picked =
        pick(nullableBlock(length, "a")) + pick(block(length, "a")) + pick(held(Holder(1)))
    if (picked != "AnyAnyAny") return picked
    if (pick(required(Holder("s"))) != "Any") return "required String"
    if (pick(required(Holder(1))) != "Int") return "required Int"
    println(nullableBlock(length, "a"))
    return "OK"
}
