// An object built inside a local function reads the variable that function captures.
interface Reader {
    fun read(): Int
}

fun box(): String {
    var count = 1
    fun make(): Reader = object : Reader {
        val tag = 10
        override fun read(): Int = count + tag
    }
    val lambda = {
        object : Reader {
            val tag = 20
            override fun read(): Int = count + tag
        }
    }
    val made = make()
    val other = lambda()
    count = 5
    return if (made.read() == 15 && other.read() == 25) "OK" else "read ${made.read()} ${other.read()}"
}
