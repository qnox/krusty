// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util.ArrayList.get` is a Java member whose result kotlinc enhances from the
// PLATFORM-SPECIFIC: overridden `List<E>.get(): E`; the enhanced scalar stays the boxed reference.
import java.util.ArrayList

fun hashOfElement(list: ArrayList<Int>) = list.get(0).hashCode()

fun hashOfKotlinList(list: List<Int>) = list.get(0).hashCode()

fun sumOfElements(list: ArrayList<Int>): Int {
    val first: Int = list.get(0)
    return first + list.get(1)
}

fun box(): String {
    val list = ArrayList<Int>()
    list.add(40)
    list.add(2)
    if (hashOfElement(list) != 40) return "fail element"
    if (hashOfKotlinList(list) != 40) return "fail kotlin list"
    if (sumOfElements(list) != 42) return "fail sum"
    return "OK"
}
