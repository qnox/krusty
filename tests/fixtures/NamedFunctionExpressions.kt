annotation class Value(val number: Int)
@Value(fun annotationName() = 1)
class Example

val declaration = fun valueName() = 1
val extension = fun kotlin.String.extensionName() = length
val groupedReceiver = fun (String).groupedName() = length
val valid = fun String.() = length
fun expression() = fun bodyName() = 1
fun branch(flag: Boolean) = if (flag) fun thenName() = 1 else fun () = 2
fun block() {
    fun localName() = 1
    localName()
}
