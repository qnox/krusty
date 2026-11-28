// A subclass reads its superclass companion's protected members unqualified, through the static
// forms every platform compiles.
open class Base {
    companion object {
        @JvmStatic protected fun first(): String = "O"
        protected const val SECOND = "K"
    }
}

class Sub : Base() {
    fun result(): String = first() + SECOND
}

fun box(): String = Sub().result()
