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
