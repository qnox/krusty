// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: the superclasses are Java classes, whose members have platform and wildcard result types.
// A `super` call has the result an ordinary call of the same member has.
class Loader : java.net.URLClassLoader(arrayOf<java.net.URL>(), Loader::class.java.classLoader) {
    fun load(name: String): Class<*> = super.loadClass(name)
    fun loadBoth(name: String): Class<*> = super.loadClass(name, false)
}

class Names : java.util.ArrayList<String>() {
    fun first(): String = super.get(0)
    fun lengthOfFirst(): Int = super.get(0).length
    fun cut(): List<String> = super.subList(0, 1)
    fun walk(): Iterator<String> = super.iterator()
}

class Table : java.util.HashMap<String, Int>() {
    fun read(key: String): Int? = super.get(key)
    fun all(): Collection<Int> = super.values
}

open class Base<T>(val value: T) {
    open fun held(): T = value
    open fun <R> echo(r: R): R = r
}

class Derived : Base<String>("abc") {
    fun size(): Int = super.held().length + super.echo("de").length + super.echo<String>("f").length
}

class Listed : java.util.ArrayList<String>() {
    fun copy(): Array<out String> = super.toArray<String>(arrayOf())
}

fun box(): String {
    val loader = Loader()
    val names = Names()
    names.add("ab")
    val table = Table()
    table["k"] = 2
    val listed = Listed()
    listed.add("z")
    val got = loader.load("java.lang.String").simpleName + loader.loadBoth("java.lang.Integer").simpleName +
        names.first() + names.lengthOfFirst() + names.cut() + names.walk().next() +
        table.read("k") + Derived().size() +
        listed.copy()[0]
    return if (got == "StringIntegerab2[ab]ab26z") "OK" else "fail: $got"
}
