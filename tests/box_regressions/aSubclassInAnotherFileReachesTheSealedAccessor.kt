// FILE: Base.kt
sealed class Base {
    class Nested : Base()
}
// FILE: Outside.kt
class Outside : Base()
// FILE: main.kt
fun box(): String {
    val nested: Base = Base.Nested()
    val outside: Base = Outside()
    return if (nested is Base.Nested && outside is Outside) "OK" else "Fail"
}
