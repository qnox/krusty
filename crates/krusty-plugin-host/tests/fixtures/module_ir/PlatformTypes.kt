package platform

fun parent(file: java.io.File) = file.parentFile

fun name(file: java.io.File) = file.name

fun local(file: java.io.File): Int {
    val parent = file.parentFile
    return use(parent)
}

fun passed(file: java.io.File): Int = use(file.parentFile)

fun use(value: java.io.File?): Int = 1

fun reversed(value: java.lang.StringBuilder) = value.reverse()

fun command(builder: java.lang.ProcessBuilder) = builder.command()

fun environment(builder: java.lang.ProcessBuilder) = builder.environment()
