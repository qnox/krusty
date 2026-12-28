// WITH_STDLIB

interface Registry {
    fun <T : Any> services(type: Class<T>): List<T>
}

class Holder {
    fun bound(): String {
        val registry = object : Registry {
            override fun <T : Any> services(type: Class<T>): List<T> = listOf(type.cast(null) as T)
        }
        return try {
            registry.services(String::class.java)
            "no exception"
        } catch (e: NullPointerException) {
            e.message!!
        }
    }
}

fun box(): String {
    val expected = "null cannot be cast to non-null type T of <root>.Holder.bound.<no name provided>.services"
    val actual = Holder().bound()
    return if (actual == expected) "OK" else actual
}
