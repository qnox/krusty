// A `val` read from a friend module's property after a smart cast keeps the declared type and is
// cast at the use: the getter's result is stored as it is, with no cast before the store.
// MODULE: lib
sealed interface RefOrDef

sealed interface TypeRef : RefOrDef {
    data class Cls(val simpleNames: List<String>) : TypeRef
}

data class PropertyDef(val name: String, val type: RefOrDef)

data class Definition(val properties: Map<String, PropertyDef>)

// MODULE: main(lib)(lib)
fun simpleNamesOf(definition: Definition): List<String> {
    val property = definition.properties["id"]
    if (property == null) return emptyList()
    if (property.type !is TypeRef.Cls) return emptyList()
    val type = property.type
    return type.simpleNames
}

fun box(): String {
    val definition = Definition(mapOf("id" to PropertyDef("id", TypeRef.Cls(listOf("String")))))
    return if (simpleNamesOf(definition) == listOf("String")) "OK" else "Fail"
}
