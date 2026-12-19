// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `Class<` reaches a JDK or JVM-only API; other targets have no equivalent.
// Declared types accept each literal only when it is typed exactly as kotlinc types it.

import kotlin.reflect.KClass

typealias Arr<T> = Array<T>
typealias Lst<T> = List<T>
typealias NullableElementList<T> = List<T?>
typealias IntMap<A> = Map<A, Int>

val array: KClass<Array<*>> = Arr::class
val list: KClass<List<*>> = Lst::class
val nullableElementList: KClass<List<*>> = NullableElementList::class
val map: KClass<Map<*, Int>> = IntMap::class
val javaArray: Class<Array<*>> = Arr::class.java
val library: KClass<ArrayList<*>> = ArrayList::class

fun box(): String {
    if (array.java.name != "[Ljava.lang.Object;") return array.java.name
    if (list.java.name != "java.util.List") return list.java.name
    if (nullableElementList.java.name != "java.util.List") return nullableElementList.java.name
    if (map.java.name != "java.util.Map") return map.java.name
    if (javaArray.name != "[Ljava.lang.Object;") return javaArray.name
    if (library.java.name != "java.util.ArrayList") return library.java.name
    return "OK"
}
