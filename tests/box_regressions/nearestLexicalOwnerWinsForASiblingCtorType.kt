
class Outer {
    class Value(val text: String)

    class Middle {
        class Value(val text: String)
        class Use(val value: Value)

        fun make(): String = Use(Value("OK")).value.text
    }
}

fun box(): String = Outer.Middle().make()
