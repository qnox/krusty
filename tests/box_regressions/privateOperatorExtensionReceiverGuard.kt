class Box(var value: Int)

class Calculator {
    fun run(): Int {
        val box = Box(1)
        val sum = box + 2
        val doubled = box.twice(3)
        val looked = box["4"]
        val applied = box("5")
        return sum.value + doubled + looked + applied + (box shifted "6")
    }

    private operator fun Box.plus(amount: Int): Box = Box(value + amount)

    private operator fun Box.get(text: String): Int = value + text.length

    private operator fun Box.invoke(text: String): Int = value + text.length

    private fun Box.twice(amount: Int): Int = (value + amount) * 2

    private infix fun Box.shifted(text: String): Int = value + text.length
}

fun box(): String = if (Calculator().run() == 3 + 8 + 2 + 2 + 2) "OK" else "fail"
