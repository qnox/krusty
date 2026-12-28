// Through a `*` receiver the array's element is `Holder<Owner<Captured>>`. The extension's `T` is
// that type: reading the capture as `*` there would give a type the array is not.
class Holder<T>(val name: String)

class Owner<T>(vararg names: String) {
    val holders: Array<Holder<Owner<T>>> = Array(names.size) { Holder<Owner<T>>(names[it]) }
}

fun names(owner: Owner<*>): List<String> = owner.holders.map { it.name }

fun first(owner: Owner<*>): Int = owner.holders.indexOf(owner.holders[0])

fun box(): String {
    val owner: Owner<*> = Owner<Int>("O", "K")
    if (first(owner) != 0) return "fail"
    return names(owner).joinToString("")
}
