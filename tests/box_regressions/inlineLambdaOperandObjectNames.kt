interface Named {
    fun name(): String
}
inline fun <reified T> make(): Named = object : Named {
    val type = T::class
    override fun name() = "made"
}
fun box(): String = make<String>().name().let { if (it == "made") "OK" else it }
