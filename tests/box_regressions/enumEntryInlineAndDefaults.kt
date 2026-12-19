enum class FeatureEnum(val ctorArg: Int) {
    FIRST(10) {
        val base = 3
        val deferredInit: Int

        init {
            deferredInit = base + ctorArg
        }

        inner class Inner {
            fun read(): Int = base + deferredInit
        }

        fun defaulted(y: Int = base * 2): Int = y + deferredInit

        val getterProp: Int
            get() = base + 1

        private inline fun inlineEntryFun(): Int = base + ctorArg

        override fun shared(): Int =
            defaulted() + defaulted(1) * 100 + getterProp + inlineEntryFun() + Inner().read()
    },
    SECOND(20) {
        override fun shared(): Int = ctorArg + 2
    };

    open fun shared(): Int = ctorArg

    inline fun inlineEnumFun(): Int = ctorArg + 5

    inline val inlineEnumProp: Int
        get() = ctorArg * 2
}

fun box(): String {
    // FIRST.shared() = 19 + 14*100 + 4 + 13 + 16 = 1452
    if (FeatureEnum.FIRST.shared() != 1452) return "fail-first-shared: ${FeatureEnum.FIRST.shared()}"
    if (FeatureEnum.FIRST.inlineEnumFun() != 15) return "fail-inline-enum-fun"
    if (FeatureEnum.FIRST.inlineEnumProp != 20) return "fail-inline-enum-prop"
    if (FeatureEnum.SECOND.shared() != 22) return "fail-second-shared"
    if (FeatureEnum.SECOND.inlineEnumFun() != 25) return "fail-second-inline"
    return "OK"
}
