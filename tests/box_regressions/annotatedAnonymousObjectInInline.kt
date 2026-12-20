// WITH_STDLIB
@RequiresOptIn
annotation class InternalApi

@Retention(AnnotationRetention.RUNTIME)
annotation class RtAnn(val tag: String)

@Retention(AnnotationRetention.BINARY)
annotation class BinAnn(val tag: String)

@SubclassOptInRequired(InternalApi::class)
abstract class Pointer<out S> {
    @InternalApi
    abstract fun restore(x: Int): S?
}

interface Provider {
    fun read(): Int
}

@OptIn(InternalApi::class)
inline fun <S> makePointer(crossinline get: (Int) -> S?): Pointer<S> =
    object : Pointer<S>() {
        @InternalApi
        @RtAnn("top")
        @BinAnn("top-bin")
        override fun restore(@RtAnn("param") x: Int): S? = get(x)
    }

class Host {
    companion object {
        const val TAG = "host"
    }

    annotation class Nested(val s: String)

    inline fun make(crossinline get: () -> Int): Provider = object : Provider {
        @Nested(TAG)
        @RtAnn("member")
        override fun read(): Int = get()
    }

    inline val prop: Provider
        get() = object : Provider {
            @RtAnn("getter")
            override fun read(): Int = 7
        }
}

inline val topProp: Provider
    get() = object : Provider {
        @RtAnn("prop")
        val label: String = "ok"

        @RtAnn("top-getter")
        override fun read(): Int = if (label == "ok") 9 else 0
    }

inline fun withDefault(
    x: Provider = object : Provider {
        @RtAnn("default")
        override fun read(): Int = 11
    },
): Int = x.read()

inline fun nested(crossinline get: () -> Int): Provider = object : Provider {
    override fun read(): Int = object : Provider {
        @RtAnn("nested")
        override fun read(): Int = get()
    }.read()
}

@OptIn(InternalApi::class)
fun box(): String {
    val p = makePointer { if (it > 0) "ok:$it" else null }
    if (p.restore(3) != "ok:3") return "fail-pointer-some"
    if (p.restore(0) != null) return "fail-pointer-null"
    val host = Host()
    if (host.make { 5 }.read() != 5) return "fail-host-make"
    if (host.prop.read() != 7) return "fail-host-prop"
    if (topProp.read() != 9) return "fail-top-prop"
    if (withDefault() != 11) return "fail-default"
    if (nested { 13 }.read() != 13) return "fail-nested"
    return "OK"
}
