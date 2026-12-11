// WITH_STDLIB
enum class Level { LOW, MID, HIGH }

fun box(): String {
    if (Level.LOW.compareTo(Level.HIGH) >= 0) return "LOW.compareTo(HIGH) is not negative"
    if (Level.HIGH.compareTo(Level.LOW) <= 0) return "HIGH.compareTo(LOW) is not positive"
    if (Level.MID.compareTo(Level.MID) != 0) return "MID.compareTo(MID) is not zero"
    if (!(Level.LOW < Level.MID)) return "LOW < MID"
    if (Level.HIGH <= Level.MID) return "HIGH <= MID"
    return "OK"
}
