// `also` and `apply` return their receiver as the library's type parameter `T`. Indexing that
// result reads the array the call was made on: a reference array, a primitive array, and an
// unsigned array, read and written, and the array's `size`.
fun box(): String {
    val strings = arrayOf("x")
    val ints = intArrayOf(1)
    val unsigned = uintArrayOf(2u)
    strings.also { }[0] = "y"
    ints.apply { }[0] = 3
    unsigned.also { }[0] = 4u
    val read = strings.also { }[0] == "y" && strings.also { }.get(0) == "y" &&
        strings.apply { }[0] == "y" && ints.apply { }[0] == 3 && intArrayOf(5).also { }[0] == 5 &&
        unsigned.also { }[0] == 4u
    val sizes = strings.also { }.size == 1 && ints.also { }.size == 1 && unsigned.apply { }.size == 1
    return if (read && sizes) "OK" else "fail"
}
