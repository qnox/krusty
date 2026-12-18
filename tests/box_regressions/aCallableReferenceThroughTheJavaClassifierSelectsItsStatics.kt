// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.lang` reaches a JDK or JVM-only API; other targets have no equivalent.
// A callable reference whose LHS names the JDK class keeps that class's statics, through a
// package-qualified path or an explicit import, while the reference's types are the mapped
// Kotlin ones (`copyValueOf` returns `kotlin.String`).

import java.lang.Integer

fun box(): String {
val copy: (CharArray) -> String = java.lang.String::copyValueOf
val hex: (Int) -> String = Integer::toHexString
val digit: (Char) -> Boolean = java.lang.Character::isDigit
if (hex(255) != "ff") return "Fail: hex"
if (!digit('7')) return "Fail: digit"
return copy(charArrayOf('O', 'K'))
}
