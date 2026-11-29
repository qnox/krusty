// A non-null safe-call receiver proves the chain's stable root non-null for the rest of the chain:
// in `a?.f()?.g(a)` the second selector runs only when `a?.f()` is non-null, so `a` is non-null.
class Config(val name: String) {
    fun get(key: String): Config? = if (key == "missing") null else Config(name + key)
    fun invoke(config: Config): String = name + ":" + config.name
}

fun oneLink(config: Config?): String? = config?.get("k")?.invoke(config)

fun twoLinks(config: Config?): String? = config?.get("k")?.get("j")?.invoke(config)

fun box(): String {
    if (oneLink(Config("a")) != "ak:a") return "one link"
    if (twoLinks(Config("b")) != "bkj:b") return "two links"
    if (oneLink(null) != null) return "null root"
    if (Config("c").get("missing")?.invoke(Config("d")) != null) return "null link"
    return "OK"
}
