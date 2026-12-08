// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

@Deprecated("", level = DeprecationLevel.HIDDEN)
object D
class HiddenCompanion {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    companion object
}
enum class E { D, HiddenCompanion }
fun <T : E> bound(value: T): T = value
fun use(value: E): E = value
fun box(): String {
    val first: E = D
    if (first != E.D) return "initializer"
    if (use(HiddenCompanion) != E.HiddenCompanion) return "expected type"
    if (bound(D) != E.D) return "type parameter"
    return "OK"
}
