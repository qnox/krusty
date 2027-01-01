// A class literal of a reified function type is the function classifier of its arity.
inline fun <reified T : Any> nameOf(): String = T::class.simpleName ?: "?"

inline fun <reified A : Any, reified B : Any> sameClass(): Boolean = A::class == B::class

fun box(): String {
    val plain = nameOf<(Int) -> Boolean>()
    if (plain != "Function1") return "FAIL plain: $plain"
    val receiver = nameOf<Int.(String, Int) -> Unit>()
    if (receiver != "Function3") return "FAIL receiver: $receiver"
    if (!sameClass<(Int) -> Boolean, (String) -> Unit>()) return "FAIL same arity"
    if (sameClass<(Int) -> Boolean, (Int, Int) -> Boolean>()) return "FAIL other arity"
    return "OK"
}
