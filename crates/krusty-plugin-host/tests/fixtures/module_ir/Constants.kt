package constants

const val TOP = 100

private const val NEGATIVE = -1

internal const val TEXT = "a" + "b"

const val SMALL: Short = 7

object Tags {
    const val SUCCESS = TOP + 1

    const val FAILED: Long = -1L
}

class Holder {
    companion object {
        const val NAME = "holder"

        const val MARK = 'c'
    }
}

fun describe(): String = "$TOP ${Tags.SUCCESS} ${Holder.NAME} $TEXT ${Holder.MARK}"

fun sum(): Int = TOP + Tags.SUCCESS + NEGATIVE

fun failed(): Long = Tags.FAILED

fun small(): Short = SMALL

fun bounds(): String = "${Int.MAX_VALUE} ${Long.MIN_VALUE} ${java.lang.Integer.MIN_VALUE}"

fun pick(x: Int): Int = if (x == TOP) Tags.SUCCESS else (NEGATIVE)

const val TINY: UByte = 200u

const val WIDE: UShort = 65535u

const val COUNT = 4294967295u

const val HUGE = 18446744073709551615uL

fun unsignedValues(value: UInt): Boolean = value == 3u || value == COUNT

fun unsignedLong(): ULong = HUGE
