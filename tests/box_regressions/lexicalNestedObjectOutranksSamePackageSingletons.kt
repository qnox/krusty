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

// A nested classifier without an object value leaves the name to an outer rung.
object Hidden

object Twice {
    val tag = "file"
}

object Inner {
    val tag = "file"
}

class Valueless {
    class Hidden

    fun value(): Any = Hidden
}

class Outer {
    object Twice {
        val tag = "outer"
    }

    class Middle {
        class Twice

        fun value(): Any = Twice
    }
}

class Derived : Base() {
    class Middle {
        class Inherited

        fun value(): Any = Inherited
    }
}

class Accompanied {
    class Inner {
        companion object
    }

    fun value(): Any = Inner
}

// A `HIDDEN` object supplies no value either, whether it is the classifier or its companion.
object HiddenCompanion

object HiddenObject

class CompanionOwner {
    class HiddenCompanion {
        @Deprecated("", level = DeprecationLevel.HIDDEN)
        companion object

        val picked: Any = HiddenCompanion
    }
}

class ObjectOwner {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    object HiddenObject

    val picked: Any = HiddenObject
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
    if (Valueless().value() !== Hidden) return "valueless"
    if (Outer.Middle().value() !== Outer.Twice) return "outer"
    if (Derived.Middle().value() !== Base.Inherited) return "inherited outward"
    if (Accompanied().value() !== Accompanied.Inner.Companion) return "accompanied"
    if (CompanionOwner.HiddenCompanion().picked !== HiddenCompanion) return "hidden companion"
    if (ObjectOwner().picked !== HiddenObject) return "hidden object"
    return "OK"
}
