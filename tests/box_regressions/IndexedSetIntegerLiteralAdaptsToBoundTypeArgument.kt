class Col<T>(val n: String)
class Stmt {
    var log = ""
    operator fun <S> set(c: Col<S>, v: S) { log += c.n + "=" + v + ";" }
    operator fun <S> get(c: Col<S>): S? = null
}
fun insert(f: (Stmt) -> Unit): Stmt { val s = Stmt(); f(s); return s }
val by = Col<Byte>("by")
val sm = Col<Short>("sm")
val n = Col<Number>("n")
val l = Col<Long>("l")
fun box(): String {
    val s = insert {
        it[by] = 13
        it[sm] = -10
        it[n] = 42
        it[l] = 5
    }
    return if (s.log == "by=13;sm=-10;n=42;l=5;") "OK" else s.log
}
