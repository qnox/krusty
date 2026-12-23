import java.io.File

class Outcome(val ok: Boolean)

fun <T> echo(file: File, name: String, value: T): T = value

fun other(): Outcome = Outcome(false)

fun branch(flag: Boolean): String {
    val outcome =
        if (flag) {
            val file = File("x")
            val name = file.path
            echo(file, name, Outcome(true))
        } else {
            other()
        }
    return if (outcome.ok) "yes" else "no"
}

fun box(): String {
    if (branch(true) != "yes") return "fail true branch"
    if (branch(false) != "no") return "fail false branch"
    return "OK"
}
