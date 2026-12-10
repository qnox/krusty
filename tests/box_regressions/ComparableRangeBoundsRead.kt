// WITH_STDLIB

class Version(val major: Int, val minor: Int) : Comparable<Version> {
    override fun compareTo(other: Version): Int {
        val byMajor = major.compareTo(other.major)
        return if (byMajor != 0) byMajor else minor.compareTo(other.minor)
    }
}

fun <T : Comparable<T>> between(start: T, endInclusive: T): ClosedRange<T> = start..endInclusive

fun box(): String {
    val lower = Version(1, 2)
    val upper = Version(3, 4)
    val versions = lower..upper
    if (versions.start !== lower) return "fail 1"
    if (versions.endInclusive !== upper) return "fail 2"

    val words = between("a", "d")
    if (words.start != "a") return "fail 3"
    if (words.endInclusive != "d") return "fail 4"
    return "OK"
}
