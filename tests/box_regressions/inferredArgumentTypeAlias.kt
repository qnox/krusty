// WITH_STDLIB
// A typealias on an argument's type travels through type-argument inference into the call's result.

class S

fun <T, C : MutableCollection<T>> col(x: T, c: C): C = c
fun <X> same(x: X): X = x
fun <X> X.me(): X = this
fun <X> pick(a: X, b: X): X = a
fun <X> first(values: Iterable<X>): X = values.first()
fun <X> orNull(x: X): X? = x
fun <X : Any> orElse(x: X?): X = x!!
fun <X> give(make: () -> X): X = make()

class Box<V>(val v: V) {
    fun read(): V = v
}

fun <X> wrap(x: X): Box<List<X>> = Box(listOf(x))

fun constructed() = ArrayList<S>()
fun passedThrough() = same(ArrayList<S>())
fun passedTwice() = same(same(ArrayList<S>()))
fun boundedByTheSecond() = col(S(), ArrayList<S>())
fun nestedInAResult() = Box(LinkedHashMap<S, S>())
val inProperty = same(HashSet<S>())
fun joined(flag: Boolean) = if (flag) ArrayList<S>() else ArrayList<S>()
fun inVararg() = listOf(ArrayList<S>())
fun inPair() = mapOf(S() to ArrayList<S>())
fun onExtensionReceiver() = ArrayList<S>().me()
fun returnedByScopeFunction() = ArrayList<S>().also { }
fun fromMemberRead() = Box(ArrayList<S>()).v
fun fromMemberCall() = Box(ArrayList<S>()).read()
fun fromSupertypeArgument() = first(listOf(ArrayList<S>()))
fun nestedInAnArgument() = same(listOf(ArrayList<S>()))
fun nullableResult() = orNull(ArrayList<S>())
fun nonNullResult() = orElse(ArrayList<S>())
fun fromLambda() = give { ArrayList<S>() }
fun fromRun() = run { ArrayList<S>() }
fun wrappedTwice() = wrap(ArrayList<S>())
fun equalTypes() = pick(ArrayList<S>(), ArrayList<S>())
fun widened() = pick<Any>(ArrayList<S>(), S())
fun unrelated() = pick(ArrayList<S>(), S())

fun box(): String {
    passedThrough().add(S())
    boundedByTheSecond().add(S())
    val sizes = listOf(
        constructed().size,
        passedTwice().size,
        nestedInAResult().v.size,
        inProperty.size,
        joined(true).size,
        inVararg().size,
        inPair().size,
        onExtensionReceiver().size,
        returnedByScopeFunction().size,
        fromMemberRead().size,
        fromMemberCall().size,
        fromSupertypeArgument().size,
        nestedInAnArgument().size,
        nullableResult()!!.size,
        nonNullResult().size,
        fromLambda().size,
        fromRun().size,
        wrappedTwice().v.size,
        equalTypes().size,
    )
    widened()
    unrelated()
    return if (sizes == listOf(0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)) "OK" else "$sizes"
}
