// WITH_STDLIB
// A value-class element read from a list and passed on as a generic argument is the box the list
// holds: no `unbox-impl` followed by `box-impl` re-creates it.
OPTIONAL_JVM_INLINE_ANNOTATION
value class BackupId(val value: String)

fun <T> same(expected: T, actual: T): Boolean = expected == actual

fun box(): String {
    val ids = mutableListOf<BackupId>()
    ids.add(BackupId("bkp-1"))
    if (!same(BackupId("bkp-1"), ids[0])) return "element"
    if (same(BackupId("other"), ids[0])) return "other"
    return "OK"
}
