//! Object and companion static-field property reads and writes match `kotlinc` receiver
//! evaluation and `INSTANCE` loading rules across `<clinit>`, inline lambdas, instance methods,
//! `@JvmStatic`, and external callers.

use super::common;

const SOURCE: &str = r#"inline fun <T> T.withInline(f: T.() -> Unit): T {
    this.f()
    return this
}

class Acc {
    var out: String = ""
    fun append(s: String) {
        out += s
    }
}

fun getO(): O = O
fun getC(): Host.Companion = Host
fun getIC(): I.Companion = I

object O {
    private val priv = "p"
    val pub = "u"
    internal val intr = "i"
    private var privVar = "pv"
    var pubVar = "uv"
    internal var intrVar = "iv"
    var pubPrivSet = "pps"
        private set
    val deferredVal: String
    @JvmField val jf = "jf"
    @JvmField var jfv = "jfv"
    @JvmStatic val js = "js"
    @JvmStatic var jsv = "jsv"

    val r1 = priv
    val r2 = O.priv
    val r3 = pub
    val r4 = O.pub
    val r5 = Acc().withInline { append(priv) }
    val r6 = Acc().withInline { append(pub) }
    val r7 = Acc().withInline { append(O.priv) }
    val r8 = Acc().withInline { append(O.pub) }

    init {
        priv.hashCode()
        O.priv.hashCode()
        getO().priv.hashCode()
        pub.hashCode()
        O.pub.hashCode()
        getO().pub.hashCode()
        intr.hashCode()
        O.intr.hashCode()
        pubPrivSet.hashCode()
        O.pubPrivSet.hashCode()
        jf.hashCode()
        O.jf.hashCode()
        getO().jf.hashCode()
        js.hashCode()
        O.js.hashCode()
        privVar = "a"
        O.privVar = "b"
        pubVar = "c"
        O.pubVar = "d"
        getO().pubVar = "e"
        intrVar = "f"
        O.intrVar = "g"
        pubPrivSet = "h"
        O.pubPrivSet = "i"
        getO().pubPrivSet = "j"
        deferredVal = "k"
        jfv = "l"
        O.jfv = "m"
        getO().jfv = "n"
        jsv = "o"
        O.jsv = "p"
    }

    fun m() {
        priv.hashCode()
        O.priv.hashCode()
        getO().priv.hashCode()
        pub.hashCode()
        O.pub.hashCode()
        getO().pub.hashCode()
        val x: O = this
        x.pub.hashCode()
        x.priv.hashCode()
        intr.hashCode()
        O.intr.hashCode()
        pubPrivSet.hashCode()
        O.pubPrivSet.hashCode()
        jf.hashCode()
        O.jf.hashCode()
        getO().jf.hashCode()
        js.hashCode()
        O.js.hashCode()
        privVar = "a"
        O.privVar = "b"
        pubVar = "c"
        O.pubVar = "d"
        getO().pubVar = "e"
        pubPrivSet = "h"
        O.pubPrivSet = "i"
        getO().pubPrivSet = "j"
        jfv = "l"
        O.jfv = "m"
        getO().jfv = "n"
        jsv = "o"
        O.jsv = "p"
        Acc().withInline {
            append(priv)
            append(pub)
            pubVar = "w1"
            privVar = "w2"
        }
    }

    @JvmStatic
    fun s() {
        priv.hashCode()
        O.priv.hashCode()
        pub.hashCode()
        O.pub.hashCode()
        privVar = "s1"
        O.privVar = "s2"
        pubVar = "s3"
        O.pubVar = "s4"
    }
}

class Host {
    companion object {
        private val cPriv = "cp"
        val cPub = "cu"
        private var cPrivVar = "cpv"
        var cPubVar = "cuv"
        @JvmField var cjf = "cjf"

        val cr1 = cPriv
        val cr2 = Companion.cPriv
        val cr3 = cPub
        val cr4 = Companion.cPub
        val cr5 = Acc().withInline { append(cPriv) }
        val cr6 = Acc().withInline { append(cPub) }

        init {
            cPrivVar = "a"
            Companion.cPrivVar = "b"
            cPubVar = "c"
            Companion.cPubVar = "d"
            cjf = "e"
            Companion.cjf = "f"
            getC().cjf = "g"
        }

        fun cm() {
            cPriv.hashCode()
            Companion.cPriv.hashCode()
            cPub.hashCode()
            Companion.cPub.hashCode()
            cPrivVar = "a"
            Companion.cPrivVar = "b"
            cPubVar = "c"
            Companion.cPubVar = "d"
            cjf = "e"
            Companion.cjf = "f"
            getC().cjf = "g"
        }
    }

    fun outer() {
        cjf = "h"
        Companion.cjf = "i"
        getC().cjf = "j"
    }
}

interface I {
    companion object {
        private val ip = "p"
        val iu = "u"
        private var ipv = "pv"
        var iuv = "uv"
        val ir1 = ip
        val ir2 = Companion.ip
        val ir3 = iu
        val ir4 = Companion.iu

        init {
            ipv = "a"
            Companion.ipv = "b"
            iuv = "c"
            Companion.iuv = "d"
        }

        fun im() {
            ip.hashCode()
            Companion.ip.hashCode()
            iu.hashCode()
            Companion.iu.hashCode()
            getIC().iu.hashCode()
            ipv = "a"
            Companion.ipv = "b"
            iuv = "c"
            Companion.iuv = "d"
            getIC().iuv = "e"
        }
    }
}

fun outside() {
    O.jfv = "o1"
    getO().jfv = "o2"
    Host.cjf = "c1"
    Host.Companion.cjf = "c2"
    getC().cjf = "c3"
}

fun box(): String {
    O.m()
    O.s()
    Host.cm()
    Host().outer()
    I.im()
    outside()
    return if (O.r6.out == "u" && O.jfv == "o2" && Host.cjf == "c3" && I.iu == "u") {
        "OK"
    } else {
        "FAIL"
    }
}
"#;

#[test]
fn object_static_field_receivers_match_kotlinc() {
    for class in [
        "O",
        "Host",
        "Host$Companion",
        "I$Companion",
        "ObjectStaticFieldReceiverKt",
    ] {
        common::assert_class_matches_kotlinc("ObjectStaticFieldReceiver", SOURCE, class);
    }
    common::expect_box_same_as_kotlinc(SOURCE, "ObjectStaticFieldReceiverRun");
}
