// Equality on a `T & Any` value over a nullable scalar bound compares the box the value is held in,
// in `==` and in a `when`, while arithmetic and ordering read the scalar.
fun <T : Boolean?> booleans(x: T & Any, y: T & Any): Boolean = x == y && x == true

fun <T : Int?> ints(x: T & Any, y: T & Any): Boolean = x == y && x != 2 && 1 == x && x + 1 == 2 && x < 3

fun <T : Int?> intAndScalar(x: T & Any, y: Int, z: Int?): Boolean = x == y && y == x && x == z

fun <T : Byte?> bytes(x: T & Any, y: Byte, z: T & Any): Boolean = x == y && y == x && x == z

fun <T : Short?> shorts(x: T & Any, y: Short): Boolean = x == y && x == 1.toShort()

fun <T : Long?> longs(x: T & Any): Boolean = x == 1L

fun <T : Char?> chars(x: T & Any): Boolean = x != 'b'

fun <T : Float?> floats(x: T & Any, y: Float): Boolean = x == y

fun <T : Double?> doubles(x: T & Any, y: T & Any): Boolean = x == y && x == 1.0

fun <T : Boolean?> booleanWhen(x: T & Any): Int = when (x) { true -> 1; false -> 2 }

fun <T : Int?> intWhen(x: T & Any): Int = when (x) { 1 -> 1; else -> 2 }

fun <T : Boolean?> narrowedWhen(x: T): Int = if (x != null) when (x) { true -> 1; false -> 2 } else 0

fun box(): String {
    if (!booleans<Boolean?>(true, true)) return "boolean"
    if (!ints<Int?>(1, 1) || !intAndScalar<Int?>(1, 1, 1)) return "int"
    if (!bytes<Byte?>(1, 1, 1) || !shorts<Short?>(1, 1)) return "small"
    if (!longs<Long?>(1L) || !chars<Char?>('a')) return "long or char"
    if (!floats<Float?>(1.0f, 1.0f) || !doubles<Double?>(1.0, 1.0)) return "floating"
    if (booleanWhen<Boolean?>(false) != 2 || intWhen<Int?>(1) != 1) return "when"
    if (narrowedWhen(true) != 1 || narrowedWhen<Boolean?>(null) != 0) return "narrowed when"
    return "OK"
}
