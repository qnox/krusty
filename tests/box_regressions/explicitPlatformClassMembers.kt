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

    val sequence: Any = "xyz"
    val javaSequence = sequence as java.lang.CharSequence
    if (javaSequence.length() != 3) return "CharSequence.length()"
    if (javaSequence.charAt(1) != 'y') return "CharSequence.charAt()"

    val failure: Any = IllegalStateException("boom")
    val javaThrowable = failure as java.lang.Throwable
    if (javaThrowable.getMessage() != "boom") return "Throwable.getMessage()"
    if (javaThrowable.getCause() != null) return "Throwable.getCause()"

    val annotation: Any = Deprecated("old")
    if ((annotation as java.lang.annotation.Annotation).annotationType() != Deprecated::class.java) {
        return "Annotation.annotationType()"
    }

    val kotlinSequence: CharSequence = "xyz"
    if (kotlinSequence.length != 3 || kotlinSequence[1] != 'y') return "kotlin.CharSequence members"
    val kotlinThrowable: Throwable = IllegalStateException("boom")
    if (kotlinThrowable.message != "boom" || kotlinThrowable.cause != null) return "kotlin.Throwable members"

    val kotlinEnum: Enum<*> = Color.RED
    if (kotlinEnum.ordinal != 0 || kotlinEnum.name != "RED") return "kotlin.Enum members"
    return "OK"
}
