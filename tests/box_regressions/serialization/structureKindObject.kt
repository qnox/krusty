// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.descriptors.StructureKind

// A library object extending a sealed class is materialized from the runtime KLIB on every lane.
fun box(): String {
    if (StructureKind.CLASS.toString() != "CLASS") return "FAIL CLASS: ${StructureKind.CLASS}"
    if (StructureKind.LIST.toString() != "LIST") return "FAIL LIST: ${StructureKind.LIST}"
    return "OK"
}
