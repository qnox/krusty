class Test {
    var storage = "Fail"

    var Int.foo: String
        get() = storage
        private set(str: String) {
            storage = str
        }

    var String.bar: Int
        get() = storage.length
        protected set(value) {
            storage = value.toString()
        }

    fun test(): String {
        val i = 1
        i.foo = "OK"
        return i.foo
    }
}

fun box(): String = Test().test()
