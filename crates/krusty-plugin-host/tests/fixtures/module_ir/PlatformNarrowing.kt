package narrowing

fun declared(file: java.io.File): Int {
    val parent: java.io.File = file.parentFile
    return use(parent)
}

fun returned(file: java.io.File): java.io.File = file.parentFile

fun passed(file: java.io.File): Int = use(file.parentFile)

fun received(file: java.io.File): String = file.parentFile.name

fun named(file: java.io.File): String = file.name

fun use(value: java.io.File): Int = 1

fun measured(file: java.io.File): Int = file.parentFile.name.length
