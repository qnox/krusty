// FILE: Main.kt
package repro
OPTIONAL_JVM_INLINE_ANNOTATION value class Token(val text: String)
class Project<T>(val value: T, val render: (T) -> String)
fun box(): String {
val project = Project(Token("OK")) { token -> token.text }
return project.render(project.value)
}
