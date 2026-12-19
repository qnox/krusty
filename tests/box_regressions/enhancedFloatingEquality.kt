fun box(): String {
    val list = ArrayList<Double>()
    list.add(Double.NaN)
    list.add(0.0)
    // A platform-typed Double compares by IEEE order, as a plain Double does.
    if (list[0] == Double.NaN) return "NaN equals NaN"
    if (list[0] != Double.NaN) { } else return "NaN is not unequal to NaN"
    if (list[1] != -0.0) return "zero differs from negative zero"
    if (list[1] == 1.0) return "zero equals one"
    return "OK"
}
