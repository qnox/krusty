fun box(): String {
    val bytes = "hié😀".encodeToByteArray()
    if (bytes.size != 8) return "size " + bytes.size
    if (bytes[2] != (-61).toByte() || bytes[3] != (-87).toByte()) return "two-byte"
    if (bytes[4] != (-16).toByte() || bytes[7] != (-128).toByte()) return "surrogate pair"
    if (bytes.decodeToString() != "hié😀") return "round trip"
    if ("hello".encodeToByteArray(1, 4).decodeToString() != "ell") return "range"
    if ("".encodeToByteArray().size != 0) return "empty"
    if ("hé".encodeToByteArray(0, 2, true).size != 3) return "strict"
    return "OK"
}
