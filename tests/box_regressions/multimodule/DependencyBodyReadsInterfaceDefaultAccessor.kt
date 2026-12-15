// A dependency body that reads a property whose getter an interface implements by default
// (`val isNullable: Boolean get() = false`) through the interface dispatches to the instance's
// override, or to that default, on every lane: on Native and Wasm the body is lowered from the
// library's KLIB.
// MODULE: lib
interface Descriptor {
    val isNullable: Boolean get() = false
    val name: String
}

class Plain : Descriptor {
    override val name: String = "plain"
}

class Nullable : Descriptor {
    override val name: String = "nullable"
    override val isNullable: Boolean = true
}

fun describe(descriptor: Descriptor): String =
    descriptor.name + if (descriptor.isNullable) "?" else ""

// MODULE: main(lib)
fun box(): String {
    val plain = describe(Plain())
    val nullable = describe(Nullable())
    return if (plain == "plain" && nullable == "nullable?") "OK" else plain + " " + nullable
}
