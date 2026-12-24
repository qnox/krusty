private const val subject = "BB"

fun single() = when (subject) {
    "BB" -> 1
    else -> 2
}

fun noMatch() = when ("A") {
    "B" -> 1
    else -> 2
}

fun collision() = when (subject) {
    "Aa" -> 1
    "BB" -> 2
    else -> 3
}

fun distinctSubjects() = when {
    "A" == "B" -> 1
    "C" == "C" -> 2
    else -> 3
}

fun repeatedLiteralWithoutSubject() = when {
    "A" == "B" -> 1
    "A" == "C" -> 2
    "A" == "A" -> 3
    else -> 4
}

private fun unitValue() {}

fun nullableUnitNoMatch() = when ("A") {
    "B" -> unitValue()
    else -> null
}

fun nullableUnitMatch() = when ("A") {
    "A" -> unitValue()
    else -> null
}

fun box(): String {
    if (single() != 1) return "single"
    if (noMatch() != 2) return "noMatch"
    if (collision() != 2) return "collision"
    if (distinctSubjects() != 2) return "distinctSubjects"
    if (repeatedLiteralWithoutSubject() != 3) return "repeatedLiteralWithoutSubject"
    if (nullableUnitNoMatch() != null) return "nullableUnitNoMatch"
    if (nullableUnitMatch() == null) return "nullableUnitMatch"
    return "OK"
}
