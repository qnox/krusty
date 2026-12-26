// A library class hierarchy declares nested type aliases, which name another type and run no
// initializer, so they must not keep the subclasses from being materialized with the library body
// that reads one of their properties.
// MODULE: lib
// FILE: Library.kt
package units

sealed class Span {
    abstract val nanos: Long

    sealed class DateBased : Span() {
        typealias Days = DayBased
        typealias Months = MonthBased

        class DayBased(val days: Int) : DateBased() {
            override val nanos: Long get() = days * DAY
        }

        class MonthBased(val months: Int) : DateBased() {
            override val nanos: Long get() = months * MONTH
        }
    }

    companion object {
        const val DAY: Long = 86_400_000_000_000L
        const val MONTH: Long = 30 * DAY
    }
}

fun daysOf(span: Span.DateBased.DayBased): Int = span.days

inline fun nanosOf(span: Span): Long = span.nanos

// MODULE: main(lib)
// FILE: main.kt
import units.*

fun box(): String {
    val days = Span.DateBased.DayBased(3)
    val months = Span.DateBased.MonthBased(2)
    if (daysOf(days) != 3) return "days ${daysOf(days)}"
    if (nanosOf(days) != 3 * Span.DAY) return "day nanos ${nanosOf(days)}"
    if (nanosOf(months) != 2 * Span.MONTH) return "month nanos ${nanosOf(months)}"
    return "OK"
}
