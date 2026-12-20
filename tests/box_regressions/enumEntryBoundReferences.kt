// WITH_STDLIB

enum class X {
    B {
        override val value = "O"
        val rThis = this::value
        val rImplicit = ::value
        val rInherited = this::inherited
        val rImplicitInherited = ::inherited
        val rFun = this::foo
        val rImplicitFun = ::foo
        val rBaseFun = this::baseFun
        val rImplicitBaseFun = ::baseFun
        val rName = this::name
        val rToString = this::toString
        val rInLambda = { this::value }
        val rNested = object {
            fun outerRef() = this@B::value
        }
        val base: X = this
        val rBase = base::value

        override fun foo(): String = "K"

        fun check(): String {
            if (rThis.get() != "O") return "fail rThis"
            if (rImplicit.get() != "O") return "fail rImplicit"
            if (rInherited.get() != "INH") return "fail rInherited"
            if (rImplicitInherited.get() != "INH") return "fail rImplicitInherited"
            if (rFun.invoke() != "K") return "fail rFun"
            if (rImplicitFun.invoke() != "K") return "fail rImplicitFun"
            if (rBaseFun.invoke() != "BF") return "fail rBaseFun"
            if (rImplicitBaseFun.invoke() != "BF") return "fail rImplicitBaseFun"
            if (rName.get() != "B") return "fail rName"
            if (rToString.invoke() != "B") return "fail rToString"
            if (rInLambda().get() != "O") return "fail rInLambda"
            if (rNested.outerRef().get() != "O") return "fail rNested"
            if (rBase.get() != "O") return "fail rBase"
            return rThis.get() + rFun.invoke()
        }

        override fun runCheck(): String = check()
    },
    C {
        override val value = "O"
        val rImplicitInLambda = { ::value }

        override fun foo(): String = "K"
        override fun runCheck(): String = rImplicitInLambda().get()
    };

    abstract val value: String
    val inherited: String = "INH"
    abstract fun foo(): String
    fun baseFun(): String = "BF"
    abstract fun runCheck(): String
}

fun outside() = X.B::value

fun box(): String {
    if (outside().get() != "O") return "fail outside"
    if (X.C.runCheck() != "O") return "fail C"
    return X.B.runCheck()
}
