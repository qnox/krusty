// WITH_STDLIB
// FILE: Holder.kt
class Holder(val seed: String = "seed") {
    val items: List<String>
        field = mutableListOf<String>()

    val backed: Any
        field: String = "ok"

    constructor(a: String, b: String = "ctor") : this("$a:$b") {
        items.add(b)
    }

    fun record(label: String = "default", target: MutableList<String> = items): Int {
        target.add(label)
        return items.size
    }

    inline fun <reified T : Any> recordInline(
        label: String = T::class.simpleName ?: "anon",
        noinline block: (List<String>) -> String = { "$label:${it.size}:${this.items.size}" },
    ): String = block(items)

    inline val countInline: Int
        get() = items.size

    internal inline fun mutateInline(item: String): MutableList<String> {
        items.add(item)
        return items
    }

    internal inline val mutableItems: MutableList<String>
        get() = items

    internal inline fun readBacked(): String = backed

    internal inline fun readBackedLen(): Int = backed.length

    private inline fun privateAdd(item: String) {
        items.add(item)
    }

    fun addViaPrivate(item: String): Int {
        privateAdd(item)
        return items.size
    }
}

internal class InternalHolder {
    val values: List<String>
        field = mutableListOf<String>()

    inline fun addAndRead(x: String): MutableList<String> {
        values.add(x)
        return values
    }
}

class Marker

internal inline fun viaAnon(): Int {
    val o = object {
        val innerProp: Any
            field: String = "abc"
        val len: Int = innerProp.length
        fun size(): Int = innerProp.length
    }
    return o.len + o.size()
}

fun withLocalDefault(
    value: String = run {
        class LocalHolder {
            val backed: Any
                field: String = "local"
            fun read(): String = "$backed:${backed.length}"
        }
        LocalHolder().read()
    },
): String = value

// FILE: Main.kt
fun box(): String {
    val h1 = Holder()
    if (h1.seed != "seed") return "fail-seed"
    if (h1.record() != 1) return "fail-record-default"
    val tag = h1.recordInline<Marker>()
    if (tag != "Marker:1:1") return "fail-tag:$tag"
    if (h1.countInline != 1) return "fail-count-inline:${h1.countInline}"
    val mutated = h1.mutateInline("inline")
    if (mutated != listOf("default", "inline")) return "fail-mutate:$mutated"
    h1.mutableItems.add("prop")
    if (h1.addViaPrivate("priv") != 4) return "fail-priv:${h1.items}"
    if (h1.items != listOf("default", "inline", "prop", "priv")) return "fail-items:${h1.items}"
    if (h1.readBacked() != "ok" || h1.readBackedLen() != 2) return "fail-backed:${h1.readBacked()}"
    if (viaAnon() != 6) return "fail-via-anon:${viaAnon()}"

    val h2 = Holder("x", "ctor")
    if (h2.seed != "x:ctor" || h2.items != listOf("ctor")) return "fail-ctor:${h2.seed}:${h2.items}"

    val ih = InternalHolder()
    if (ih.addAndRead("inner") != listOf("inner")) return "fail-internal:${ih.values}"

    if (withLocalDefault() != "local:5") return "fail-local:${withLocalDefault()}"
    return "OK"
}
