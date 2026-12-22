var gb: UByte = 1u
var gbn: UByte? = null
var gs: UShort = 2u
var gi: UInt = 3u
var gl: ULong = 4uL
var gk: UInt = 5u
    get() = field + 1u

class Updater {
    fun update() {
        gb = (gb + 1u).toUByte()
        gbn = 9u
        gs = (gs + 2u).toUShort()
        gi = gi + 3u
        gl = gl + 4uL
        gk = 10u
    }
}

fun box(): String {
    Updater().update()
    if (gb != 2u.toUByte()) return "fail gb: $gb"
    if (gbn != 9u.toUByte()) return "fail gbn: $gbn"
    if (gs != 4u.toUShort()) return "fail gs: $gs"
    if (gi != 6u) return "fail gi: $gi"
    if (gl != 8uL) return "fail gl: $gl"
    if (gk != 11u) return "fail gk: $gk"
    gbn = null
    if (gbn != null) return "fail gbn null"
    return "OK"
}
