// An enum entry's argument takes the same value class boxing as any other argument: a value class
// read inside it, or passed to a parameter of a supertype, is boxed.
fun take(value: Any) = value.toString()

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val raw: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

enum class Taken(val first: String, val second: String) {
    A(take(Count(1)), take(Name("a"))),
    B("${Count(2)}", listOf(Name("b")).toString()),
}

enum class Widened(val any: Any, val count: Count?) {
    A(Count(3), Count(4)),
    B(Name("c"), null),
}

enum class Defaulted(val shown: String = take(Count(5))) {
    A,
    B(take(Count(6))),
}

fun box(): String {
    val taken = "${Taken.A.first};${Taken.A.second};${Taken.B.first};${Taken.B.second}"
    if (taken != "Count(raw=1);Name(text=a);Count(raw=2);[Name(text=b)]") return "taken: $taken"
    val widened = "${Widened.A.any};${Widened.A.count};${Widened.B.any};${Widened.B.count}"
    if (widened != "Count(raw=3);Count(raw=4);Name(text=c);null") return "widened: $widened"
    val defaulted = "${Defaulted.A.shown};${Defaulted.B.shown}"
    if (defaulted != "Count(raw=5);Count(raw=6)") return "defaulted: $defaulted"
    return "OK"
}
