
class Outer {
    inner class First(val value: String)

    inner class Second(val first: First) {
        fun read(): String = first.value
    }

    fun make(): String = Second(First("OK")).read()
}

fun box(): String = Outer().make()
