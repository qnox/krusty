// MODULE: lib
// FILE: Lib.kt
OPTIONAL_JVM_INLINE_ANNOTATION
value class Key(val id: Int)

class DirectDMap(private val backing: Map<Key, String>) : Map<Key, String> by backing

open class GenericDMap<K, V>(private val backing: Map<K, V>) : Map<K, V> by backing

class SubGenericDMap(backing: Map<Key, String>) : GenericDMap<Key, String>(backing)

// MODULE: main(lib)
// FILE: Main.kt
fun box(): String {
    val dm = DirectDMap(mapOf(Key(1) to "O"))
    val gm = GenericDMap(mapOf(Key(1) to "O"))
    if (dm[Key(1)] != "O" || dm[Key(9)] != null) return "fail dm"
    if (gm[Key(1)] != "O" || gm[Key(9)] != null) return "fail gm"
    val sgm = SubGenericDMap(mapOf(Key(1) to "O"))
    if (sgm[Key(1)] != "O" || sgm[Key(9)] != null) return "fail sgm"
    return "OK"
}
