interface Left {
    fun leftTag(): String
}

interface Right {
    fun rightTag(): String
}

class Dual(private val name: String) : Left, Right {
    override fun leftTag(): String = "L:$name"
    override fun rightTag(): String = "R:$name"
}

class Holder {
    var longProp: Long = 0L
    var customBacked: Long = 0L
    var customLong: Long
        get() = customBacked
        set(value) {
            customBacked = value * 2L
        }
    var leftMember: Left = Dual("init")
    var rightMember: Right = Dual("init")
    var leftSetterBacked: String = ""
    var leftSetter: Left
        get() = Dual(leftSetterBacked)
        set(value) {
            leftSetterBacked = value.leftTag()
        }
    var rightSetterBacked: String = ""
    var rightSetter: Right
        get() = Dual(rightSetterBacked)
        set(value) {
            rightSetterBacked = value.rightTag()
        }
}

var topLong: Long = 0L
var topLeft: Left = Dual("topInit")
var topRight: Right = Dual("topInit")

fun assignConstantAndIntersection(x: Any): String {
    var localLong: Long = 0L
    localLong = 1 + 2

    val holder = Holder()
    holder.longProp = 3 + 4
    holder.customLong = 5 + 6
    topLong = 7 + 8

    var localLeft: Left = Dual("none")
    var localRight: Right = Dual("none")
    if (x is Left && x is Right) {
        localLeft = x
        localRight = x
        holder.leftMember = x
        holder.rightMember = x
        holder.leftSetter = x
        holder.rightSetter = x
        topLeft = x
        topRight = x
    }

    return listOf(
        localLong.toString(),
        holder.longProp.toString(),
        holder.customLong.toString(),
        topLong.toString(),
        localLeft.leftTag(),
        localRight.rightTag(),
        holder.leftMember.leftTag(),
        holder.rightMember.rightTag(),
        holder.leftSetterBacked,
        holder.rightSetterBacked,
        topLeft.leftTag(),
        topRight.rightTag(),
    ).joinToString("|")
}

fun box(): String {
    val actual = assignConstantAndIntersection(Dual("v"))
    val expected = "3|7|22|15|L:v|R:v|L:v|R:v|L:v|R:v|L:v|R:v"
    return if (actual == expected) "OK" else "unexpected: $actual"
}
