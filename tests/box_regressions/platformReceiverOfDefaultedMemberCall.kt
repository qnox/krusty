// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java collection get returns a platform-typed receiver, a JVM declaration.
import java.util.concurrent.CopyOnWriteArrayList

data class Token(val id: String, val by: String? = null, val uses: Int = 0)

class Counter(val base: Int) {
    fun plus(extra: Int = 1, scale: Int = 1): Int = (base + extra) * scale
}

class Registry {
    private val tokens = CopyOnWriteArrayList<Token>()
    private val counters = HashMap<String, Counter>()
    private val loose = CopyOnWriteArrayList<Token?>()

    fun add(token: Token) {
        tokens.add(token)
        loose.add(null)
    }

    fun revoke(index: Int, by: String) {
        tokens[index] = tokens[index].copy(by = by)
    }

    fun everything(index: Int): Token = tokens[index].copy()

    fun complete(index: Int): Token = tokens[index].copy(id = "x", by = "y", uses = 1)

    fun reordered(index: Int): Token = tokens[index].copy(uses = 2, id = "r")

    fun local(index: Int): Token {
        val token = tokens.get(index)
        return token.copy(by = "local")
    }

    fun member(name: String): Int = counters.getValue(name).plus(scale = 2)

    fun platformMap(name: String): Int = counters.get(name)!!.plus()

    fun nullable(index: Int): Token? = loose[index]?.copy(by = "n")

    fun register(name: String, counter: Counter) { counters[name] = counter }
}

fun box(): String {
    val registry = Registry()
    registry.add(Token("a"))
    registry.revoke(0, "me")
    if (registry.everything(0) != Token("a", "me")) return "fail 1"
    if (registry.complete(0) != Token("x", "y", 1)) return "fail 2"
    if (registry.reordered(0) != Token("r", "me", 2)) return "fail 3"
    if (registry.local(0).by != "local") return "fail 4"
    registry.register("c", Counter(3))
    if (registry.member("c") != 8) return "fail 5"
    if (registry.platformMap("c") != 4) return "fail 6"
    if (registry.nullable(0) != null) return "fail 7"
    return "OK"
}
