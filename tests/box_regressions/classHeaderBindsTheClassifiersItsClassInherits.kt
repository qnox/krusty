// A class's own primary-constructor header sees the class's body scope, so the classifiers the
// class inherits rank ahead of a same-named top-level classifier and an explicit import, in a
// parameter type and in a default value alike. An expression root commits to that classifier too:
// `Token.Child()` is `Base.Token.Child`, although the top-level `Token` has no `Child`.
import kotlin.text.Regex

open class Base {
    class Token {
        class Child
    }
    class Regex
}

class Token

class Holder(
    val token: Token = Token(),
    val child: Any = Token.Child(),
    val regex: Regex = Regex(),
) : Base()

fun box(): String {
    val holder = Holder(token = Base.Token(), regex = Base.Regex())
    val defaults = Holder()
    val text = "${defaults.token is Base.Token}/${defaults.child is Base.Token.Child}/" +
        "${defaults.regex is Base.Regex}/${holder.token is Base.Token}"
    return if (text == "true/true/true/true") "OK" else text
}
