fun box(): String {
    val nothing = Nothing::class
    if (nothing != Nothing::class) return "not equal to itself"
    if (nothing == String::class) return "equal to String::class"
    if (Nothing::class == Any::class) return "equal to Any::class"
    return "OK"
}
