// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `Class<` reaches a JDK or JVM-only API; other targets have no equivalent.
// `java.lang.Void` is the class `Nothing` erases to, but a reference to it, a class literal or a
// Java member's generic signature, names that ordinary Java class (`KClass<Void>`, not
// `KClass<Nothing>`).

import kotlin.reflect.KClass
fun <T> peek(type: Class<T>): T? = if (type.isInstance(null)) type.cast(null) else null
fun voidClass(): Class<Void> = Void::class.java
fun qualifiedVoidClass(): Class<Void> = java.lang.Void::class.java
fun voidKClass(): KClass<Void> = Void::class
fun inferredVoid() = peek(Void::class.java)
fun declaredVoid(): Void? = peek(Void::class.java)
fun primitiveVoid(): Class<Void> = Void.TYPE
fun box(): String {
    val names = listOf(voidClass().name, qualifiedVoidClass().name, voidKClass().java.name)
    if (names.any { it != "java.lang.Void" }) return "wrong class: $names"
    if (inferredVoid() != null || declaredVoid() != null) return "not null"
    return if (primitiveVoid().name == "void") "OK" else "wrong TYPE: ${primitiveVoid()}"
}
