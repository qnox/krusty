fun box(): String {
    val lone = charArrayOf('a', "D800".toInt(16).toChar(), 'b').concatToString()
    if (!lone.encodeToByteArray().contentEquals(byteArrayOf(97, -17, -65, -67, 98))) return "lone surrogate"
    try {
        return "strict accepted " + lone.encodeToByteArray(throwOnInvalidSequence = true).size
    } catch (e: CharacterCodingException) {
    }
    return "OK"
}
