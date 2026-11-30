fun box(): String {
    val builder: CharSequence = StringBuilder("hello")
    return try {
        builder.subSequence(4, 3)
        "accepted"
    } catch (e: IllegalArgumentException) {
        "illegal argument"
    } catch (e: IndexOutOfBoundsException) {
        "out of bounds"
    }
}
