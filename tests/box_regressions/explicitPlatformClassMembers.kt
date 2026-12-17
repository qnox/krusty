// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.lang.*` classes exist only on the JVM; a Kotlin type reference that names
// one writes the ordinary Java class, which keeps every member the JDK declares and the JDK's own
// member names, unlike the Kotlin builtin it realizes.

enum class Color { RED }

fun box(): String {
    val entry: Any = Color.RED
    val declaring = (entry as java.lang.Enum<*>).declaringClass
    if (declaring != Color::class.java) return "Enum.declaringClass: $declaring"
    if ((entry as java.lang.Enum<*>).name() != "RED") return "Enum.name()"

    val text: Any = "abc"
    val javaString = text as java.lang.String
    if (javaString.compareToIgnoreCase("ABC") != 0) return "String.compareToIgnoreCase"
    if (javaString.length != 3) return "String.length"

    val number: Any = 42
    if ((number as java.lang.Number).intValue() != 42) return "Number.intValue()"
    if ((number as java.lang.Number).longValue() != 42L) return "Number.longValue()"

    val kotlinEnum: Enum<*> = Color.RED
    if (kotlinEnum.ordinal != 0 || kotlinEnum.name != "RED") return "kotlin.Enum members"
    return "OK"
}
