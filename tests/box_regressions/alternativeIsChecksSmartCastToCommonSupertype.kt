interface Declaration
interface Member : Declaration
interface Callable : Member
interface Alias : Member
interface Klass : Member

class Content {
    val members = mutableListOf<Member>()
    operator fun plusAssign(member: Member) {
        members.add(member)
    }
}

class FunctionDeclaration : Callable
class AliasDeclaration : Alias

fun collect(declaration: Declaration, content: Content) {
    when (declaration) {
        is Callable, is Alias -> content += declaration
        else -> {}
    }
}

fun viaOr(declaration: Declaration, members: MutableList<Member>) {
    if (declaration is Callable || declaration is Alias) members.add(declaration)
}

fun viaNegatedAnd(declaration: Declaration, members: MutableList<Member>) {
    if (!(declaration !is Callable && declaration !is Alias)) {
        members.add(declaration)
    } else {
        members.add(FunctionDeclaration())
    }
}

fun box(): String {
    val content = Content()
    collect(FunctionDeclaration(), content)
    collect(AliasDeclaration(), content)
    collect(object : Declaration {}, content)
    if (content.members.size != 2) return "FAIL when: ${content.members.size}"

    val members = mutableListOf<Member>()
    viaOr(FunctionDeclaration(), members)
    viaOr(object : Declaration {}, members)
    viaNegatedAnd(AliasDeclaration(), members)
    if (members.size != 2) return "FAIL or: ${members.size}"
    return "OK"
}
