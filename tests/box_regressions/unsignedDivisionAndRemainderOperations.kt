fun opaqueInt(value: Int): Int = value
fun opaqueLong(value: Long): Long = value

fun box(): String {
    // Values above `Int.MAX_VALUE` / `Long.MAX_VALUE` differ between signed and unsigned division.
    val ui = opaqueInt(-2).toUInt()
    val uj = opaqueInt(3).toUInt()
    if (ui / uj != 1431655764u) return "UInt div: ${ui / uj}"
    if (ui % uj != 2u) return "UInt rem: ${ui % uj}"
    val ul = opaqueLong(-2L).toULong()
    val um = opaqueLong(3L).toULong()
    if (ul / um != 6148914691236517204uL) return "ULong div: ${ul / um}"
    if (ul % um != 2uL) return "ULong rem: ${ul % um}"
    if (uint(5) / ui != 0u) return "small over large"
    return "OK"
}

fun uint(value: Int): UInt = value.toUInt()
