
interface GenericAction<T> {
    fun apply(value: T): String
}

enum class EntryEnum : GenericAction<String> {
    ONLY {
        override fun apply(value: String): String = value
    }
}

fun box(): String {
    val action: GenericAction<String> = EntryEnum.ONLY
    return action.apply("OK")
}
