// A function reference written inside a local function reaches its target through an accessor,
// which follows the accessors the enclosing members' own code needs.
fun box(): String {
    fun a(): String {
        fun b(): String {
            fun c() = "O"
            val rc = ::c
            return rc()
        }
        val rb = ::b
        return rb()
    }
    fun d() = "K"
    val ra = ::a
    val rd = ::d
    return if (H().run() == "OK") ra() + rd() else "fail"
}

class H {
    fun run(): String {
        fun x(): String {
            fun y() = "O"
            return (::y)()
        }
        val l = { x() }
        fun z() = "K"
        return l() + (::z)()
    }
}
