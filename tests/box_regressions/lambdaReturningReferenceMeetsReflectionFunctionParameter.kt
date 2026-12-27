import kotlin.reflect.KFunction1

fun upper(s: String): String = s.uppercase()

fun <A, B> take(supplier: () -> KFunction1<A, B>): KFunction1<A, B> = supplier()

fun inferred() = take { ::upper }

fun box(): String = inferred()("o") + "K"
