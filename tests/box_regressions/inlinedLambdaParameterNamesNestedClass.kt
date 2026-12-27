// WITH_STDLIB
// The counterpart of `inlineOnlyCallReceiverCastNamesNoNestedClass.kt`: here `Map.Entry` is the
// type of a parameter the inlined lambda declares (`it`, or a destructured entry), so kotlinc's
// type mapper maps it and the class file lists it in `InnerClasses`.
fun lambdaWithIt(map: Map<Int, String>): List<Pair<Int, String>> = map.entries.map { it.toPair() }

fun lambdaDestructured(map: Map<Int, String>): List<String> = map.map { (key, value) -> "$key=$value" }

fun box(): String {
    val map = mapOf(1 to "a", 2 to "b")
    if (lambdaWithIt(map) != listOf(1 to "a", 2 to "b")) return "it: ${lambdaWithIt(map)}"
    if (lambdaDestructured(map) != listOf("1=a", "2=b")) return "destructured: ${lambdaDestructured(map)}"
    return "OK"
}
