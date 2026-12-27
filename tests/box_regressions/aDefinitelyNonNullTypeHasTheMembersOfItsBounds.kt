// WITH_STDLIB
fun <T : Comparable<T>?> less(x: T & Any, y: T & Any) = x < y

fun <T : Int?> plus(x: T & Any) = x + 1

fun <T : Int?> greater(x: T & Any) = x > 1

fun <T : List<Int>?> iterate(x: T & Any): Int {
    var sum = 0
    for (i in x) sum += i + x[0]
    return sum
}

fun <T : (() -> Int)?> call(x: T & Any) = x()

fun <T : Boolean?> both(x: T & Any) = !x && x

fun <T : Boolean?> either(x: T & Any) = !x || x

fun <T : Pair<Int, Int>?> destructure(x: T & Any): Int {
    val (a, b) = x
    return a + b
}

fun <T : Map<Int, Int>?> lookup(x: T & Any) = x[1]

fun <T> hashed(v: T & Any) = v.hashCode() + 1

fun box(): String {
    val results = listOf(
        less<String>("a", "b"),
        plus<Int?>(1),
        greater<Int?>(2),
        iterate<List<Int>?>(listOf(1, 2)),
        call<(() -> Int)?> { 7 },
        both<Boolean?>(true),
        either<Boolean?>(false),
        destructure<Pair<Int, Int>?>(Pair(3, 4)),
        lookup<Map<Int, Int>?>(mapOf(1 to 9)),
        hashed<Int?>(4),
    ).joinToString(",")
    return if (results == "true,2,true,5,7,false,true,7,9,5") "OK" else results
}
