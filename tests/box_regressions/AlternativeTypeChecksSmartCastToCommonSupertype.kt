interface Declaration { val name: String }
interface Member : Declaration { fun render(): String }
class Function(override val name: String) : Member { override fun render() = "fun $name" }
class Alias(override val name: String) : Member { override fun render() = "alias $name" }
class Klass(override val name: String) : Declaration

class Content {
    val members: MutableList<Member> = mutableListOf()
    val classes: MutableList<Klass> = mutableListOf()
}

fun collect(content: Content, declaration: Declaration) {
    when (declaration) {
        is Function, is Alias -> content.members += declaration
        is Klass -> content.classes += declaration
        else -> error("Unexpected declaration: ${declaration.name}")
    }
}

fun describe(declaration: Declaration): String =
    if (declaration is Function || declaration is Alias) declaration.render() else declaration.name

fun skipped(declaration: Declaration): String {
    if (declaration !is Function && declaration !is Alias) return declaration.name
    return declaration.render()
}

fun box(): String {
    val content = Content()
    for (declaration in listOf(Function("f"), Alias("a"), Klass("K"))) collect(content, declaration)
    if (content.members.map { it.render() } != listOf("fun f", "alias a")) return "members"
    if (content.classes.map { it.name } != listOf("K")) return "classes"
    if (describe(Alias("x")) != "alias x" || describe(Klass("K")) != "K") return "describe"
    if (skipped(Function("g")) != "fun g" || skipped(Klass("L")) != "L") return "skipped"
    if (evaluatedCast(Both(7), false) != 7 || evaluatedCast(Both(3), true) != 3) return "evaluatedCast"
    if (evaluatedCastNegated(Both(7), false) != 7) return "evaluatedCastNegated"
    return "OK"
}

interface First
interface Second { val count: Int }
class Both(override val count: Int) : First, Second

fun evaluatedCast(value: First, flag: Boolean): Int {
    if ((value as Second).count == 7 || flag) return value.count
    return 0
}

fun evaluatedCastNegated(value: First, flag: Boolean): Int {
    if (!((value as Second).count == 7 && flag)) return value.count
    return 0
}
