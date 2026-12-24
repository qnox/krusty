// LANGUAGE: +ContextParameters
interface Session
interface Ty
interface Symbol {
    val returnType: Ty
}
interface ClassSymbol : Symbol {
    val classId: String
}

context(session: Session)
val Ty.classId: String
    get() = "id"

context(_: Session)
fun Symbol.probe(receiverType: Ty?): String {
    val direct = returnType.classId
    val safe = receiverType?.classId
    val member = (this as? ClassSymbol)?.classId
    return direct + (safe ?: "") + (member ?: "")
}

class Plain(override val returnType: Ty) : Symbol
class Named(override val returnType: Ty, override val classId: String) : ClassSymbol
class Value : Ty
class Scope : Session

fun box(): String {
    val value = Value()
    val plain = with(Scope()) { Plain(value).probe(null) }
    val named = with(Scope()) { Named(value, "sym").probe(value) }
    return if (plain == "id" && named == "ididsym") "OK" else "fail:$plain:$named"
}
