// A `val` read from a friend module's property (declared nullable or not) after a smart cast keeps
// the declared type and is cast at the use: the getter's result is stored as it is, with no cast before the store.
// MODULE: lib
sealed interface RefOrDef

sealed interface TypeRef : RefOrDef {
    data class Cls(val simpleNames: List<String>) : TypeRef
}

data class PropertyDef(val name: String, val type: RefOrDef)

data class Definition(val properties: Map<String, PropertyDef>)

class Endpoint(val schema: RefOrDef?)

// MODULE: main(lib)(lib)
fun simpleNamesOf(definition: Definition): List<String> {
    val property = definition.properties["id"]
    if (property == null) return emptyList()
    if (property.type !is TypeRef.Cls) return emptyList()
    val type = property.type
    return type.simpleNames
}

fun schemaNamesOf(endpoint: Endpoint): List<String> {
    if (endpoint.schema !is TypeRef.Cls) return emptyList()
    val schema = endpoint.schema
    return schema.simpleNames
}

fun box(): String {
    val definition = Definition(mapOf("id" to PropertyDef("id", TypeRef.Cls(listOf("String")))))
    if (simpleNamesOf(definition) != listOf("String")) return "Fail: non-null property"
    if (schemaNamesOf(Endpoint(TypeRef.Cls(listOf("String")))) != listOf("String")) return "Fail: nullable property"
    return "OK"
}
