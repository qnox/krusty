const val C_INT = -2
const val C_STR = "hi"

var acc = 0

var Int.iext: Int
    get() {
        acc += 1
        return this
    }
    set(v) {
        acc += v + 10
    }

var Long.lext: Long
    get() {
        acc += 1
        return this
    }
    set(v) {
        acc += v.toInt() + 10
    }

var String.sext: Int
    get() {
        acc += 1
        return length
    }
    set(v) {
        acc += v + 10
    }

var Byte.bext: Int
    get() {
        acc += 1
        return toInt()
    }
    set(v) {
        acc += v + 10
    }

var UInt.uext: UInt
    get() {
        acc += 1
        return this
    }
    set(v) {
        acc += v.toInt() + 10
    }

var String?.next: Int
    get() = this?.length ?: 0
    set(v) {
        acc += v
    }

object Tag

class Grid {
    private val map = mutableMapOf<String, Int>()
    private val strMap = mutableMapOf<String?, Int>()

    operator fun get(i: Int): Int = map["i:$i"] ?: 0
    operator fun set(i: Int, v: Int) {
        map["i:$i"] = v
    }

    operator fun get(i: Int, j: Int): Int = map["p:$i:$j"] ?: 0
    operator fun set(i: Int, j: Int, v: Int) {
        map["p:$i:$j"] = v
    }

    operator fun get(s: String?): Int = strMap[s] ?: 0
    operator fun set(s: String?, v: Int) {
        strMap[s] = v
    }

    operator fun get(b: Byte): Int = map["b:$b"] ?: 0
    operator fun set(b: Byte, v: Int) {
        map["b:$b"] = v
    }

    operator fun get(u: UInt): Int = map["u:${u.toInt()}"] ?: 0
    operator fun set(u: UInt, v: Int) {
        map["u:${u.toInt()}"] = v
    }

    operator fun get(t: Tag): Int = map["t"] ?: 0
    operator fun set(t: Tag, v: Int) {
        map["t"] = v
    }
}

fun bump(): Int {
    acc += 100
    return 1
}

fun uncalledNonFolding(g: Grid) {
    g[1 / 0] += 1
    g[(0.0 / 0.0).toInt()] += 1
}

fun box(): String {
    acc = 0
    "1".sext += 1
    2L.lext -= 1L
    (-2).iext += 3
    (1 + 2).iext += 4
    1.toByte().bext += 2
    1u.uext += 2u
    C_INT.iext += 1
    (null as String?).next += 5

    val beforeInc = acc
    val post = (-2).iext++
    val pre = ++(1 + 2).iext
    if (post != -2 || pre != 3) return "Fail ext inc: $post / $pre"
    if (acc == beforeInc) return "Fail acc inc"

    val g = Grid()
    g[-2] = 10
    g[-2] += 1
    g[1 + 2] += 2
    g["a" + "b"] += 3
    g[null] += 4
    g[C_INT] += 5
    g[C_STR] += 6
    g[1.toByte()] += 7
    g[1u] += 8
    g[Tag] += 9
    g[bump(), -2] += 11
    g[-2, bump()] += 12

    val postIdx = g[-2]++
    val preIdx = ++g[1 + 2]

    if (postIdx != 16) return "Fail postIdx: $postIdx"
    if (preIdx != 3) return "Fail preIdx: $preIdx"
    if (g[-2] != 17) return "Fail g[-2]: ${g[-2]}"
    if (g[1 + 2] != 3) return "Fail g[3]: ${g[1 + 2]}"
    if (g["ab"] != 3 || g[null] != 4 || g[C_STR] != 6) return "Fail str/null"
    if (g[1.toByte()] != 7 || g[1u] != 8 || g[Tag] != 9) return "Fail byte/uint/tag"
    if (g[1, -2] != 11 || g[-2, 1] != 12) return "Fail multi-index"
    return "OK"
}
