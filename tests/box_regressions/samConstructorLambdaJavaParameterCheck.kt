// A lambda converted to a Java SAM through its constructor reads its parameters as platform
// values. Passing one to a non-null parameter checks it like any other local read: kotlinc keeps
// the value and calls `Intrinsics.checkNotNull`, with no expression name.
fun box(): String {
    val natural = Comparator<String> { x, y -> x.compareTo(y) }
    if (natural.compare("a", "b") >= 0) return "natural"
    val reversed: Comparator<String> = Comparator { x, y -> y.compareTo(x) }
    if (reversed.compare("a", "b") <= 0) return "reversed"
    return "OK"
}
