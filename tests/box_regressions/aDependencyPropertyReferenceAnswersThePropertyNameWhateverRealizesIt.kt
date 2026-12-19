// The same question where the accessor is RENAMED rather than mangled, and where it is neither.

fun box(): String {
    val length = String::length
    if (length.name != "length") return "fail length: ${length.name}"
    val indices = String::indices
    if (indices.name != "indices") return "fail indices: ${indices.name}"
    val size = IntArray::size
    if (size.name != "size") return "fail size: ${size.name}"
    return "OK"
}
