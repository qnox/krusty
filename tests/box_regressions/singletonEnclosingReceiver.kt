inline fun on(f: () -> Any?): Any? = f()
fun capture(f: () -> Any?): Any? = f()
fun captureInt(f: () -> Int): Int = f()
inline fun <T> T.myRun(f: T.() -> Any?): Any? = f()
fun <T> T.myCaptureRun(f: T.() -> Any?): Any? = f()
fun interface Sam { fun call(): Any? }
fun takeSam(s: Sam): Any? = s.call()

open class Base {
    open fun bf(): String = "B"
    fun baseOnly(): String = "BO"
}

object SubObj : Base() {
    override fun bf(): String = "Sub"
    fun inlineSuper(): Any? = on { super.bf() }
    fun nonInlineSuper(): Any? = capture { super.bf() }
    fun nonInlineBaseOnly(): Any? = capture { baseOnly() }
}

interface HelperIface {
    fun g(): Any?
    fun h(): String
    fun p(): String
}

object O {
    var backingProp: Int = 10
        get() = on { field } as Int
    var backingCapProp: Int = 20
        get() = captureInt { field }

    val propDirect: Any = this
    val propInline: Any? = on { this }
    val propNonInline: Any? = capture { this }

    var initResult: String = ""

    init {
        val iDirect: Any = this
        val iInline = on { this }
        val iNonInline = capture { this }
        if (iDirect === O && iInline === O && iNonInline === O) {
            initResult = "OK"
        }
    }

    fun helper(): String = "O"
    private fun privHelper(): String = "privO"

    fun directThis(): Any = this
    fun directMember(): String = helper()
    fun String.extDirect(): Any = this@O
    fun String.extDirectMember(): String = helper()

    fun inlineLambdaThis(): Any? = on { this }
    fun inlineLambdaMember(): Any? = on { helper() }
    fun inlineLambdaPrivMember(): Any? = on { privHelper() }
    fun inlineRecvLambdaThis(): Any? = "x".myRun { this@O }

    fun nonInlineLambdaThis(): Any? = capture { this }
    fun nonInlineLambdaMember(): Any? = capture { helper() }
    fun nonInlineLambdaPrivMember(): Any? = capture { privHelper() }
    fun nonInlineRecvLambdaThis(): Any? = "x".myCaptureRun { this@O }

    fun samThis(): Any? = takeSam { this }
    fun anonFunThis(): Any? = capture(fun(): Any = this)
    fun inlineAnonFunThis(): Any? = on(fun(): Any = this)

    fun localFunThis(): Any {
        fun g(): Any = this
        return g()
    }
    fun localFunMember(): String {
        fun g(): String = helper()
        return g()
    }
    fun localFunPrivMember(): String {
        fun g(): String = privHelper()
        return g()
    }

    fun anonObjThis(): HelperIface = object : HelperIface {
        override fun g(): Any = this@O
        override fun h(): String = helper()
        override fun p(): String = privHelper()
    }

    fun localClassThis(): HelperIface {
        class L : HelperIface {
            override fun g(): Any = this@O
            override fun h(): String = helper()
            override fun p(): String = privHelper()
        }
        return L()
    }

    fun anonOwnCap(): Sam = object : Sam {
        override fun call(): Any? = capture { this }
    }

    fun anonOuterCap(): Sam = object : Sam {
        override fun call(): Any? = capture { this@O }
    }

    fun nestedLambda(): Any? = capture { capture { this } }
    fun inlineInNonInline(): Any? = capture { on { this } }
    fun nonInlineInInline(): Any? = on { capture { this } }

    fun callExtDirect(): Any = "x".extDirect()
    fun callExtDirectMember(): String = "x".extDirectMember()
}

class PubComp {
    companion object {
        val propDirect: Any = this
        val propInline: Any? = on { this }
        val propNonInline: Any? = capture { this }
        var initResult: String = ""

        init {
            val iDirect: Any = this
            val iInline = on { this }
            val iNonInline = capture { this }
            if (iDirect === Companion && iInline === Companion && iNonInline === Companion) {
                initResult = "OK"
            }
        }

        fun helper(): String = "PC"
        private fun privHelper(): String = "privPC"
        fun directThis(): Any = this
        fun String.extDirect(): Any = this@Companion
        fun callExtDirect(): Any = "x".extDirect()
        fun inlineLambdaThis(): Any? = on { this }
        fun nonInlineLambdaThis(): Any? = capture { this }
        fun nonInlineLambdaPriv(): Any? = capture { privHelper() }
        fun localFunThis(): Any {
            fun g(): Any = this
            return g()
        }
        fun anonObjThis(): HelperIface = object : HelperIface {
            override fun g(): Any = this@Companion
            override fun h(): String = helper()
            override fun p(): String = privHelper()
        }
    }
}

class PrivComp {
    private companion object {
        fun helper(): String = "PrC"
        private fun privHelper(): String = "privPrC"
        fun directThis(): Any = this
        fun String.extDirect(): Any = this@Companion
        fun callExtDirect(): Any = "x".extDirect()
        fun inlineLambdaThis(): Any? = on { this }
        fun nonInlineLambdaThis(): Any? = capture { this }
        fun nonInlineLambdaPriv(): Any? = capture { privHelper() }
        fun localFunThis(): Any {
            fun g(): Any = this
            return g()
        }
        fun anonObjThis(): HelperIface = object : HelperIface {
            override fun g(): Any = this@Companion
            override fun h(): String = helper()
            override fun p(): String = privHelper()
        }

        fun verify(): String {
            if (directThis() !== Companion) return "d"
            if (callExtDirect() !== Companion) return "ed"
            if (inlineLambdaThis() !== Companion) return "il"
            if (nonInlineLambdaThis() !== Companion) return "nl"
            if (nonInlineLambdaPriv() != "privPrC") return "nlp"
            if (localFunThis() !== Companion) return "lf"
            val anon = anonObjThis()
            if (anon.g() !== Companion || anon.h() != "PrC" || anon.p() != "privPrC") return "ao"
            return "OK"
        }
    }

    fun checkAll(): String = verify()
}

class PrivCompInit {
    private companion object {
        val propDirect: Any = this
        val propInline: Any? = on { this }
        val propNonInline: Any? = capture { this }
        var initResult: String = ""

        val pDirect: Any
            get() = propDirect
        val pInline: Any?
            get() = propInline
        val pNonInline: Any?
            get() = propNonInline
        val iRes: String
            get() = initResult

        init {
            val iDirect: Any = this
            val iInline = on { this }
            val iNonInline = capture { this }
            if (iDirect === Companion && iInline === Companion && iNonInline === Companion) {
                initResult = "OK"
            }
        }
    }

    fun checkInit(): String {
        if (Companion.pDirect !== Companion) return "pD"
        if (Companion.pInline !== Companion) return "pI"
        if (Companion.pNonInline !== Companion) return "pN"
        if (Companion.iRes != "OK") return "init"
        return "OK"
    }
}

fun O.extDirect(): Any = this
fun O.extInline(): Any? = on { this }
fun O.extNonInline(): Any? = capture { this }
fun O.extLocalFun(): Any {
    fun g(): Any = this
    return g()
}
fun O.extAnonObj(): Sam = object : Sam {
    override fun call(): Any = this@extAnonObj
}

fun withLambdaReceiver(block: O.() -> Any?): Any? = O.block()
fun testLambdaReceiver(): Any? = withLambdaReceiver { capture { this } }
fun testLambdaReceiverInline(): Any? = withLambdaReceiver { on { this } }

enum class En {
    A {
        fun directThis(): Any = this
        fun inlineThis(): Any? = on { this }
        fun nonInlineThis(): Any? = capture { this }
        override fun check(): String {
            if (directThis() !== A) return "ed"
            if (inlineThis() !== A) return "ei"
            if (nonInlineThis() !== A) return "en"
            return "OK"
        }
    };

    abstract fun check(): String
}

fun box(): String {
    if (O.propDirect !== O || O.propInline !== O || O.propNonInline !== O) return "oProps"
    if (O.initResult != "OK") return "oInit"
    if (O.backingProp != 10 || O.backingCapProp != 20) return "oBack"
    if (O.directThis() !== O || O.directMember() != "O") return "oDirect"
    if (O.callExtDirect() !== O || O.callExtDirectMember() != "O") return "oExt"
    if (O.inlineLambdaThis() !== O || O.inlineLambdaMember() != "O") return "oInl"
    if (O.inlineLambdaPrivMember() != "privO" || O.inlineRecvLambdaThis() !== O) return "oInl2"
    if (O.nonInlineLambdaThis() !== O || O.nonInlineLambdaMember() != "O") return "oNon"
    if (O.nonInlineLambdaPrivMember() != "privO" || O.nonInlineRecvLambdaThis() !== O) return "oNon2"
    if (O.samThis() !== O || O.anonFunThis() !== O || O.inlineAnonFunThis() !== O) return "oSam"
    if (O.localFunThis() !== O || O.localFunMember() != "O" || O.localFunPrivMember() != "privO") return "oLf"
    val ao = O.anonObjThis()
    if (ao.g() !== O || ao.h() != "O" || ao.p() != "privO") return "oAo"
    val lc = O.localClassThis()
    if (lc.g() !== O || lc.h() != "O" || lc.p() != "privO") return "oLc"
    val ownCap = O.anonOwnCap()
    val outerCap = O.anonOuterCap()
    if (ownCap.call() !== ownCap || outerCap.call() !== O) return "oOwnOuter"
    if (O.nestedLambda() !== O || O.inlineInNonInline() !== O || O.nonInlineInInline() !== O) return "oNest"

    if (SubObj.inlineSuper() != "B" || SubObj.nonInlineSuper() != "B" || SubObj.nonInlineBaseOnly() != "BO") return "sub"

    if (PubComp.propDirect !== PubComp || PubComp.propInline !== PubComp || PubComp.propNonInline !== PubComp) return "pcProps"
    if (PubComp.initResult != "OK") return "pcInit"
    if (PubComp.directThis() !== PubComp || PubComp.callExtDirect() !== PubComp) return "pcDir"
    if (PubComp.inlineLambdaThis() !== PubComp || PubComp.nonInlineLambdaThis() !== PubComp) return "pcLam"
    if (PubComp.nonInlineLambdaPriv() != "privPC" || PubComp.localFunThis() !== PubComp) return "pcLf"
    val pcao = PubComp.anonObjThis()
    if (pcao.g() !== PubComp || pcao.h() != "PC" || pcao.p() != "privPC") return "pcAo"

    if (PrivComp().checkAll() != "OK") return "privComp"
    if (PrivCompInit().checkInit() != "OK") return "privCompInit"

    if (O.extDirect() !== O || O.extInline() !== O || O.extNonInline() !== O) return "ext"
    if (O.extLocalFun() !== O || O.extAnonObj().call() !== O) return "ext2"
    if (testLambdaReceiver() !== O || testLambdaReceiverInline() !== O) return "lr"

    if (En.A.check() != "OK") return "en"

    return "OK"
}
