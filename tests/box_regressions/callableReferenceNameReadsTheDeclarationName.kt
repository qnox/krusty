// `name` of a reference that binds no value reads the referenced declaration's name. kotlinc
// never creates that reference, so it writes no class for it, and the references around it are
// numbered as if it were not there.

class Box<T>(item: T) {
    var item: T = item
}

class Plain

fun answer(): Int = 42

val topLevel = "top"

fun direct(): String {
    val box = Box("b")
    Box<String>::item.set(box, "c")
    if (Box<String>::item.name != "item") return "Fail item name"
    if (::answer.name != "answer") return "Fail answer name"
    if (::topLevel.name != "topLevel") return "Fail topLevel name"
    if (::Plain.name != "<init>") return "Fail constructor name"
    return Box<String>::item.get(box)
}

fun viaMember(): String {
    class Local {
        fun read(): String {
            val box = Box("b")
            Box<String>::item.set(box, "d")
            return Box<String>::item.name + "=" + Box<String>::item.get(box)
        }
    }
    return Local().read()
}

fun box(): String {
    if (direct() != "c") return "Fail direct: ${direct()}"
    if (viaMember() != "item=d") return "Fail viaMember: ${viaMember()}"
    return "OK"
}
