interface AbstractEnumMemberIf {
    fun abstractPart(): String
}

interface DefaultEnumMemberIf {
    fun defaultPart(): String = "default"
}

interface OverriddenEnumMemberIf {
    fun overriddenPart(): String
}

enum class AbstractEnumByEntry : AbstractEnumMemberIf {
    E1 {
        override fun abstractPart() = "O"
    }
}

enum class ConcreteEnumByDefault : DefaultEnumMemberIf {
    E1 {
        override fun defaultPart() = "K"
    }
}

enum class ConcreteEnumByBody : OverriddenEnumMemberIf {
    E1;

    override fun overriddenPart() = ""
}

fun box(): String =
    AbstractEnumByEntry.E1.abstractPart() +
        ConcreteEnumByDefault.E1.defaultPart() +
        ConcreteEnumByBody.E1.overriddenPart()
