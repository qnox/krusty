// `length`, `get` and `subSequence` of a `CharSequence` answer the program's own objects, whether
// the class implements it directly or through an interface of the program, with or without bodies
// there, beside the library's own text.

interface Plain : CharSequence
interface Full : CharSequence {
    override val length: Int get() = 3
    override fun get(index: Int): Char = 'a' + index
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = "sub$startIndex$endIndex"
}
interface Further : Full
class P : Plain {
    override val length: Int get() = 2
    override fun get(index: Int): Char = 'x' + index
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = "p$startIndex$endIndex"
}
class F : Full
class G : Further
class H : Full { override fun get(index: Int): Char = 'h' }
class D(text: CharSequence) : Plain, CharSequence by text
fun <T : Plain> generic(t: T) = "${t.length} ${t[0]} ${t.subSequence(0, 1)}"
fun read(c: CharSequence) = "${c.length} ${c[1]} ${c.subSequence(0, 1)}"
fun box(): String {
    val s = StringBuilder("builder")
    var out = ""
    for (c in listOf<CharSequence>(P(), F(), G(), H(), "string", s)) out += read(c) + ";"
    val p: Plain = P()
    val f: Full = F()
    val g: Further = G()
    out += "${p.length} ${p[0]} ${p.subSequence(1, 2)};${f.length} ${f[0]} ${f.subSequence(1, 2)};${g.length} ${g[0]} ${g.subSequence(1, 2)};"
    out += "${P().length} ${F()[2]} ${H().subSequence(2, 3)}"
    val d: Plain = D("delegated")
    val o: Full = object : Full {}
    out += ";${d.length} ${d[0]} ${d.subSequence(0, 3)};${generic(P())};${o.length} ${o[1]} ${o.subSequence(0, 2)}"
    val expected = "2 y p01;3 b sub01;3 b sub01;3 h sub01;6 t s;7 u b;2 x p12;3 a sub12;3 a sub12;2 c sub23;9 d del;2 x p01;3 b sub02"
    return if (out == expected) "OK" else out
}
