// WITH_STDLIB
import kotlin.time.DurationUnit

// An enum declared in the standard library: its constants, `values()`, `valueOf`, `entries`
// and the Enum members every constant inherits, read from a source file.
fun box(): String {
    if (DurationUnit.SECONDS.ordinal != 3) return "FAIL ordinal: ${DurationUnit.SECONDS.ordinal}"
    if (DurationUnit.valueOf("HOURS") !== DurationUnit.HOURS) return "FAIL valueOf"
    if (DurationUnit.values().size != 7) return "FAIL values: ${DurationUnit.values().size}"
    if (DurationUnit.entries.size != 7) return "FAIL entries: ${DurationUnit.entries.size}"
    if (DurationUnit.SECONDS.compareTo(DurationUnit.MINUTES) >= 0) return "FAIL compareTo"
    if (DurationUnit.DAYS.name != "DAYS") return "FAIL name: ${DurationUnit.DAYS.name}"
    return "OK"
}
