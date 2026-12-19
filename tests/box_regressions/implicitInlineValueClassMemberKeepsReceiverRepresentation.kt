OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineValue(val value: Int) {
private companion object { private const val CONSTANT = "OK" }
fun read(): String = readConstant()
private inline fun readConstant(): String = CONSTANT
}
fun box(): String = InlineValue(1).read()
