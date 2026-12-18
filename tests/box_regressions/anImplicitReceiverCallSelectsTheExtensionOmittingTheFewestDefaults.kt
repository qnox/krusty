interface Comp
fun <T : Comp> T.mk(id: String = "", source: Any? = null, arch: Int? = null): String = "three"
fun <T : Comp> T.mk(source: Any? = null): String = "O"
fun <T : Comp> T.inferred() = mk()
fun <T : Comp> T.deferred() = lazy { mk() }
fun Comp.declared(): String = mk()
object C : Comp
fun box(): String {
val all = C.inferred() + C.deferred().value + C.declared()
return if (all == "OOO") "OK" else all
}
