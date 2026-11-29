// A lambda checked against an expected function type takes that type's result, also when the result
// names only a type parameter of the enclosing declaration: its class implements `() -> List<T>`,
// not the body's own `ArrayList<T>`.

fun supplyConcrete(): () -> List<Int> = { arrayListOf(1) }

fun <T> supply(items: ArrayList<T>): () -> List<T> = { items }

fun box(): String {
    if (supplyConcrete()() != listOf(1)) return "FAIL concrete"
    if (supply(arrayListOf(1))() != listOf(1)) return "FAIL type parameter"
    return "OK"
}
