interface Declaration { val name: String }
interface Member : Declaration
class Function(override val name: String) : Member
class Klass(override val name: String) : Declaration

class Content {
    val members: MutableList<Member> = mutableListOf()
}

fun collect(content: Content, declaration: Declaration) {
    if (declaration is Member) content.members += declaration
}

fun box(): String {
    val content = Content()
    collect(content, Function("f"))
    collect(content, Klass("K"))
    return if (content.members.map { it.name } == listOf("f")) "OK" else "fail"
}
