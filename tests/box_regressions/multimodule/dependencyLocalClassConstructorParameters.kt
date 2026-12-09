// MODULE: library
// FILE: Library.kt
package fixture

interface Handle {
    fun dispose()
}

fun schedule(label: String, weight: Int): String {
    val suffix = "!"
    class Block(source: String, private val extra: Int) : Handle, () -> String {
        private var held: String? = source + "#" + extra
        override fun invoke(): String = (held ?: "disposed") + suffix
        override fun dispose() {
            held = null
        }
        fun weight(): Int = extra * 2
    }
    val block = Block(label, weight)
    val first = block()
    block.dispose()
    val other = Block(label + label, weight + 1)
    return first + "/" + block() + "/" + block.weight() + "/" + other()
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val scheduled = schedule("abc", 3)
    return if (scheduled == "abc#3!/disposed!/6/abcabc#4!") "OK" else "fail: $scheduled"
}
