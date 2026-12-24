// WITH_STDLIB
// An annotation member declared as KClass is stored as java.lang.Class and rebuilt when it is
// read. A var captured by a local function and by an inline lambda must keep that rebuilt value.

import kotlin.reflect.KClass

annotation class Tag(val type: KClass<*>)

fun box(): String {
    val tag = Tag(String::class)
    var kind: KClass<*>? = null
    fun read(): Boolean = kind == String::class
    kind = tag.type
    if (!read()) return "local"
    if (run { kind != String::class }) return "block"
    return "OK"
}
