// A smart cast of an extension receiver (`this` of `String?`) stays visible to implicit-receiver
// calls inside receiver lambdas nested below the check, for a top-level extension and a member
// extension alike.

class Out(var text: String = "")

fun build(block: Out.() -> Unit): Out = Out().also(block)

fun String.shout(): String = uppercase()

class Host {
    fun String.twice(): String = this + this

    fun String?.describe(): String {
        if (this == null) return "none"
        return build { text = shout() + twice() }.text
    }

    fun run(value: String?): String = value.describe()
}

fun String?.loud(): String {
    if (this == null) return "none"
    return build { text = shout() }.text
}

fun box(): String {
    if (Host().run(null) != "none") return "FAIL member null"
    if (Host().run("ab") != "ABabab") return "FAIL member ${Host().run("ab")}"
    if (null.loud() != "none") return "FAIL top null"
    if ("ab".loud() != "AB") return "FAIL top ${"ab".loud()}"
    return "OK"
}
