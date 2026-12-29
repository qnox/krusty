// A property of the enclosing instance passed to an anonymous object's `inner` superclass is read
// at the construction site and forwarded, like any other superclass argument.
fun box(): String {
    class Local {
        open inner class Inner(val s: String)

        val first = "O"
        val second = "K"

        val inInitializer = object : Inner(first) {}

        var inBlock = ""

        init {
            inBlock = object : Inner(second) {}.s
        }
    }

    val local = Local()
    return local.inInitializer.s + local.inBlock
}
