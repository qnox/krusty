import kotlin.reflect.KProperty

class Key<T>(val defaultValue: KeyStore.() -> T) {
    operator fun getValue(thisRef: KeyStore, property: KProperty<*>): T =
        defaultValue(thisRef)
}

class KeyStore(val label: String)

fun interface IntBox {
    fun get(): Int
}

inline fun <T> runInline(block: () -> T): T = block()
inline fun <T> makeCrossinline(crossinline block: () -> T): () -> T = { block() }
inline fun <T> keepNoinline(noinline block: () -> T): () -> T = block
inline fun deferSam(box: IntBox): IntBox = box
fun keepNonInline(block: () -> Int): () -> Int = block
fun <T> computeWith(block: () -> T): T = block()

val KeyStore.derivedKey by Key { "$label:${targetKey}" }
val KeyStore.targetKey by Key { "base" }

val fromLazy by lazy { laterVal + 1 }
val fromPlainLambda = { laterVal + 2 }
val fromCrossinline = makeCrossinline { laterVal + 3 }
val fromNoinline = keepNoinline { laterVal + 4 }
val fromNonInline = keepNonInline { laterVal + 5 }
val fromNonInlineNow = computeWith { laterGetter + 5 }
val fromAnonFun = fun(): Int { return laterVal + 6 }
val fromNonInlineAnon = keepNonInline(fun(): Int { return laterVal + 6 })
val fromSamInline = deferSam { laterVal + 7 }
val fromNestedLambda = runInline { { laterVal + 8 } }
val fromConst = laterConst
val fromGetterOnly = laterGetter

val laterVal = 10
const val laterConst = 20
val laterGetter: Int
    get() = 30

fun box(): String {
    val store = KeyStore("ok")
    if (store.derivedKey != "ok:base") return "fail delegate: ${store.derivedKey}"
    if (fromLazy != 11) return "fail lazy: $fromLazy"
    if (fromPlainLambda() != 12) return "fail lambda: ${fromPlainLambda()}"
    if (fromCrossinline() != 13) return "fail crossinline: ${fromCrossinline()}"
    if (fromNoinline() != 14) return "fail noinline: ${fromNoinline()}"
    if (fromNonInline() != 15) return "fail noninline: ${fromNonInline()}"
    if (fromNonInlineNow != 35) return "fail noninline now: $fromNonInlineNow"
    if (fromAnonFun() != 16) return "fail anon: ${fromAnonFun()}"
    if (fromNonInlineAnon() != 16) return "fail noninline anon: ${fromNonInlineAnon()}"
    if (fromSamInline.get() != 17) return "fail sam: ${fromSamInline.get()}"
    if (fromNestedLambda() != 18) return "fail nested: ${fromNestedLambda()}"
    if (fromConst != 20) return "fail const: $fromConst"
    if (fromGetterOnly != 30) return "fail getter: $fromGetterOnly"
    return "OK"
}
