enum class E {
    A {
        fun own(x: Int = 3): Int = x
        inline fun inl(b: () -> Int) = b() + 1
        override fun toString() = object : Any() { override fun toString() = "A" }.toString()
    };
    open fun f(): Int = 0
}
fun box(): String = if (E.A.toString() == "A") "OK" else "no"
