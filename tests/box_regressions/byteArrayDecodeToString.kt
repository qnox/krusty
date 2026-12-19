fun box(): String {
    val bytes = byteArrayOf(104, 105, -61, -87, -16, -97, -104, -128)
    if (bytes.decodeToString() != "hié😀") return "all"
    if (bytes.decodeToString(0, 2) != "hi") return "range"
    if (byteArrayOf(65, -1, 66).decodeToString() != "A�B") return "ill-formed"
    if (byteArrayOf().decodeToString() != "") return "empty"
    if (byteArrayOf(104, 105).decodeToString(0, 2, true) != "hi") return "strict"
    try {
        return "strict accepted " + byteArrayOf(65, -1, 66).decodeToString(throwOnInvalidSequence = true)
    } catch (e: CharacterCodingException) {
    }
    return "OK"
}
