// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmName` is a JVM-only annotation; other targets have no equivalent.
// A source overload pair shaped like the stdlib's: a concrete-element `@JvmName` variant beside the
// generic one. A caller's `Iterable<T>` reaches only the generic declaration, as in kotlinc.

interface Token<T>
class Letter : Token<Letter>
class Digit : Token<Digit>
class Crate<T>
@JvmName("routeLetter") fun Crate<Letter>.route(): String = "letter"
fun <T : Token<T>> Crate<T>.route(): String = "generic"
fun <T : Token<T>> viaCaller(value: Crate<T>): String = value.route()
fun box(): String {
if (viaCaller(Crate<Digit>()) != "generic") return "caller"
if (Crate<Letter>().route() != "letter") return "concrete"
return "OK"
}
