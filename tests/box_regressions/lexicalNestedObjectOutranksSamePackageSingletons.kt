object Sibling {
    val tag = "file"
}

interface WithCompanion {
    companion object {
        val tag = "file companion"
    }
}

object Inherited {
    val tag = "file"
}

object InCompanion {
    val tag = "file"
}

open class Base {
    object Inherited {
        val tag = "inherited"
    }
}

class Holder : Base() {
    object Sibling {
        val tag = "nested"
    }

    object WithCompanion {
        val tag = "nested"
    }

    companion object {
        object InCompanion {
            val tag = "in companion"
        }
    }

    fun sibling(): String = Sibling.tag

    fun withCompanion(): String = WithCompanion.tag

    fun inherited(): String = Inherited.tag

    fun inCompanion(): String = InCompanion.tag

    fun bare(): Any = Sibling

    fun aliased(): String {
        val selected = WithCompanion
        return selected.tag
    }
}

fun box(): String {
    val holder = Holder()
    if (holder.sibling() != "nested") return "sibling: ${holder.sibling()}"
    if (holder.withCompanion() != "nested") return "companion: ${holder.withCompanion()}"
    if (holder.inherited() != "inherited") return "inherited: ${holder.inherited()}"
    if (holder.inCompanion() != "in companion") return "in companion: ${holder.inCompanion()}"
    if (holder.bare() !== Holder.Sibling) return "bare"
    if (holder.aliased() != "nested") return "aliased: ${holder.aliased()}"
    return "OK"
}
