// WITH_STDLIB
// LANGUAGE: +IntrinsicConstEvaluation
annotation class Name(val value: String)
annotation class Names(vararg val values: String)

var calls = 0
fun receiver(): Int = ++calls
fun Int.extension() = this
val Int.extensionProperty get() = this
const val functionName = receiver()::extension.name
const val propertyName = receiver()::extensionProperty.name

@Name(receiver()::extension.name) fun annotated() {}
@Names("prefix", receiver()::extensionProperty.name) fun annotatedVararg() {}
fun containing() {
    fun Int.localExtension() = this
    @Name(receiver()::localExtension.name) fun local() {}
}
fun box(): String {
    val observed = receiver()::extensionProperty.name
    return if (calls == 1 && functionName == "extension" &&
        propertyName == "extensionProperty" && observed == propertyName) "OK" else "FAIL"
}
