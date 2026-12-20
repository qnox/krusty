OPTIONAL_JVM_INLINE_ANNOTATION
value class Token(val value: String) {
inline fun inspect(block: (String) -> String): String = block(value)
}
fun choose(): String {
Token("OK").inspect { return it }
return "FAIL"
}
fun box(): String = choose()
