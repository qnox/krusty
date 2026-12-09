interface Ranked {
    operator fun compareTo(other: Rank): Int
}

enum class Rank : Ranked {
    FIRST,
    SECOND
}

fun compare(rank: Ranked, other: Rank): Int = rank.compareTo(other)

fun box(): String {
    if (compare(Rank.FIRST, Rank.SECOND) >= 0) return "ascending"
    if (compare(Rank.SECOND, Rank.FIRST) <= 0) return "descending"
    if (compare(Rank.SECOND, Rank.SECOND) != 0) return "equal"
    return "OK"
}
