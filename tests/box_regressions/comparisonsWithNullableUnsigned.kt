// `==` and `!=` between a nullable unsigned on the left and a computed value on the right.
fun made(): UInt = 3u

fun sum(number: UInt): UInt = number + 7u

fun masked(number: UInt): UInt = number.and(7u)

fun calledRight(left: UInt?): Boolean = left == made()

fun summedRight(number: UInt, left: UInt?): Boolean = left == sum(number)

fun maskedRight(number: UInt, left: UInt?): Boolean = left != masked(number)

fun wide(number: ULong): ULong = number.or(1uL)

fun wideRight(number: ULong, left: ULong?): Boolean = left == wide(number)

fun variableRight(number: UInt, left: UInt?): Boolean = left == number

fun box(): String {
    val answers = "${calledRight(3u)} ${calledRight(null)} ${summedRight(1u, 8u)} " +
        "${maskedRight(9u, 1u)} ${maskedRight(9u, null)} ${wideRight(2uL, 3uL)} " +
        "${variableRight(4u, 4u)}"
    return if (answers == "true false true false true true true") "OK" else answers
}
