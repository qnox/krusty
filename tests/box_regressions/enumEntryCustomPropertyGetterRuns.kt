
enum class PropertyEnum {
    ONLY {
        override val value: String get() = "OK"
    };

    abstract val value: String
}

fun box(): String = PropertyEnum.ONLY.value
