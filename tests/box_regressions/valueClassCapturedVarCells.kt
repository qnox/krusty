// A captured `var` of a value class lives in a holder of the underlying type. The closure or local
// class that captures it takes that holder, so it keeps its own constructor.

OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val n: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class N(val s: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class A(val a: Any)

OPTIONAL_JVM_INLINE_ANNOTATION
value class G<T>(val t: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class L(val n: Long)

fun box(): String {
    var i: I = I(3)
    var s: S = S("a")
    var n: N = N(null)
    var a: A = A("x")
    var g: G<String> = G("g")
    var l: L = L(1L)
    var q: I? = null
    var w: S? = null
    val r = object {
        fun read(): String = "$i $s $n $a $g $l $q $w ${i.n + 1} ${s.s} ${g.t}"

        fun write() {
            i = I(9)
            s = S("b")
            n = N("n")
            a = A(2)
            g = G("h")
            l = L(2L)
            q = I(4)
            w = S("w")
        }
    }
    val before = r.read()
    r.write()
    val after = r.read()
    class Next {
        fun advance() {
            i = I(i.n + 1)
            s = S(s.s + "!")
        }
    }
    Next().advance()
    val add = { l = L(l.n + i.n) }
    add()
    var o: I = I(1)
    open class Base {
        open fun current(): Any = o
    }
    class Sub : Base() {
        override fun current(): Any {
            o = I(7)
            return super.current()
        }
    }
    val inherited = Sub().current()
    var p = I(3)
    class Held(val label: String) {
        constructor(q: Int) : this("q$q")

        fun read() = "$p$label"
    }
    val held = Held(4)
    p = I(5)
    val fixed = I(6)
    class Fixed(val label: String) {
        constructor(q: Int) : this("f$q")

        fun read() = "$fixed$label"
    }
    val secondary = held.read() + Held("k").read() + Fixed(1).read() + Fixed("j").read()
    val got = "$before;$after;$i $s $l;$inherited $secondary"
    val want = "I(n=3) S(s=a) N(s=null) A(a=x) G(t=g) L(n=1) null null 4 a g;" +
        "I(n=9) S(s=b) N(s=n) A(a=2) G(t=h) L(n=2) I(n=4) S(s=w) 10 b h;" +
        "I(n=10) S(s=b!) L(n=12);" +
        "I(n=7) I(n=5)q4I(n=5)kI(n=6)f1I(n=6)j"
    return if (got == want) "OK" else got
}
