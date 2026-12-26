class Box<T>(var value: T) {
    operator fun get(index: Int): T = value
}

fun sbByte(box: Box<Byte>): String = "x=${box[0]}"
fun sbShort(box: Box<Short>): String = "x=${box[0]}"
fun voByte(box: Box<Byte>): String = "${box[0]}"
fun voShort(box: Box<Short>): String = "${box[0]}"
fun listByte(items: List<Byte>): String = "x=${items[0]}"
fun listShort(items: List<Short>): String = "x=${items[0]}"
fun ifByte(flag: Boolean, box: Box<Byte>, fallback: Byte): String =
    "x=${if (flag) box[0] else fallback}"
fun ifShort(flag: Boolean, box: Box<Short>, fallback: Short): String =
    "x=${if (flag) box[0] else fallback}"

fun box(): String {
    val b = Box<Byte>(7)
    val s = Box<Short>(13)
    if (sbByte(b) != "x=7" || voByte(b) != "7") return "byte-box"
    if (sbShort(s) != "x=13" || voShort(s) != "13") return "short-box"
    if (listByte(listOf(7)) != "x=7" || listShort(listOf(13)) != "x=13") return "list"
    if (ifByte(true, b, 1) != "x=7" || ifByte(false, b, 1) != "x=1") return "if-byte"
    if (ifShort(true, s, 2) != "x=13" || ifShort(false, s, 2) != "x=2") return "if-short"
    return "OK"
}
