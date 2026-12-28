// KOTLINC_VERSION: [2.5.0,)
// A lambda that only reads the name of a reference to an outer lambda's receiver captures nothing.
fun box(): String {
    val name: () -> String = with("x") { { ::length.name } }
    return if (name() == "length") "OK" else "fail"
}
