// TARGET_BACKEND: JVM
// WITH_STDLIB
import java.nio.file.attribute.PosixFilePermission
import java.time.DayOfWeek
import java.util.concurrent.TimeUnit

class Foo {
    fun permissions() = PosixFilePermission.entries.size
    fun unitsInLambda() = { TimeUnit.entries.size }()

    inner class Inner {
        fun both() = DayOfWeek.entries.size + TimeUnit.entries.size
    }

    companion object {
        fun days() = DayOfWeek.entries.size
    }
}

object Holder {
    fun units() = TimeUnit.entries.size
}

fun topLevelLambda() = { DayOfWeek.entries.size }

inline fun inlinedUnits() = TimeUnit.entries.size

fun useInlined() = inlinedUnits()

fun box(): String {
    val foo = Foo()
    if (foo.permissions() != 9) return "permissions: ${foo.permissions()}"
    if (foo.unitsInLambda() != 7) return "unitsInLambda: ${foo.unitsInLambda()}"
    if (foo.Inner().both() != 14) return "both: ${foo.Inner().both()}"
    if (Foo.days() != 7) return "days: ${Foo.days()}"
    if (Holder.units() != 7) return "units: ${Holder.units()}"
    if (topLevelLambda()() != 7) return "topLevelLambda"
    if (useInlined() != 7) return "useInlined"
    if (PosixFilePermission.entries[0] != PosixFilePermission.OWNER_READ) return "first"
    return "OK"
}
