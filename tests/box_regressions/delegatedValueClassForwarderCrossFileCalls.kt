// FILE: decl.kt

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val text: String)

interface Ops<T> {
    fun accept(x: T): String
    fun produce(v: String): T
    val T.extTag: String
    var T.extSlot: String
}

class OpsImpl(private val box: Array<String>) : Ops<Tag> {
    override fun accept(x: Tag): String = x.text + box[0]
    override fun produce(v: String): Tag = Tag(v + box[0])
    override val Tag.extTag: String get() = text + ":" + box[0]
    override var Tag.extSlot: String
        get() = text + ":" + box[0]
        set(value) {
            box[0] = text + "=" + value
        }
}

open class BaseDelegatedOps(private val impl: Ops<Tag>) : Ops<Tag> by impl

class SubDelegatedOps(impl: Ops<Tag>) : BaseDelegatedOps(impl)

// FILE: main.kt

fun box(): String {
    val base = BaseDelegatedOps(OpsImpl(arrayOf("1")))
    if (base.accept(Tag("a")) != "a1") return "fail base accept"
    if (base.produce("b").text != "b1") return "fail base produce"
    with(base) {
        if (Tag("c").extTag != "c:1") return "fail base extTag"
        Tag("d").extSlot = "x"
        if (Tag("e").extSlot != "e:d=x") return "fail base extSlot"
    }

    val sub = SubDelegatedOps(OpsImpl(arrayOf("2")))
    if (sub.accept(Tag("a")) != "a2") return "fail sub accept"
    if (sub.produce("b").text != "b2") return "fail sub produce"
    with(sub) {
        if (Tag("c").extTag != "c:2") return "fail sub extTag"
        Tag("d").extSlot = "y"
        if (Tag("e").extSlot != "e:d=y") return "fail sub extSlot"
    }
    return "OK"
}
