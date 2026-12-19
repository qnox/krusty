// A library body asks whether a value is an instance of an annotation class the library declares,
// as the Json encoder does of a descriptor's annotations. Nothing in the program makes one.
// MODULE: lib
annotation class Discriminator(val name: String)

fun countDiscriminators(values: List<Any>): Int = values.count { it is Discriminator }

fun filterDiscriminators(values: List<Any>): Int = values.filterIsInstance<Discriminator>().size

// MODULE: main(lib)
fun box(): String {
    val values = listOf<Any>("a", 1, 2.0)
    val counted = countDiscriminators(values)
    val filtered = filterDiscriminators(values)
    return if (counted == 0 && filtered == 0) "OK" else "counted=$counted filtered=$filtered"
}
