// WITH_STDLIB
fun box(): String {
    if (1_000_000 != 1000000) return "int"
    if (0xFF_FF != 65535) return "hex"
    if (0b1010_1010 != 170) return "bin"
    if (1_000L != 1000L) return "long"
    if (1_000u != 1000u) return "uint"
    if (1_000uL != 1000uL) return "ulong"
    if (0xFFFF_FFFFu != 4294967295u) return "hexu"
    if (0xFF_FFL != 65535L) return "hexl"
    return "OK"
}
