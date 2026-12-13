// A `when` arm compares its value with the subject as `subject == value`. A value that cannot be
// null proves the subject, and every safe-call receiver its chain reads, non-null inside the arm.
enum class Kind { FIRST, SECOND }

class Policy(val kind: Kind, val minutes: Int?)

sealed interface Dialog {
    val title: (() -> String)?

    object Plain : Dialog {
        override val title: (() -> String)? = null
    }

    object Titled : Dialog {
        override val title: (() -> String)? = { "titled" }
    }
}

fun minutes(policy: Policy?): Int = when (policy?.kind) {
    Kind.FIRST -> 1
    Kind.SECOND -> policy.minutes ?: 2
    null -> 3
}

fun title(state: Dialog?): String? = when (val dialog = state) {
    Dialog.Plain -> dialog.title?.invoke() ?: "plain"
    Dialog.Titled -> dialog.title?.invoke()
    else -> "none"
}

fun literal(text: String?): Int = when (text) {
    "abc" -> text.length
    else -> -1
}

fun box(): String {
    if (minutes(null) != 3) return "fail null policy"
    if (minutes(Policy(Kind.FIRST, 9)) != 1) return "fail first"
    if (minutes(Policy(Kind.SECOND, null)) != 2) return "fail second default"
    if (minutes(Policy(Kind.SECOND, 7)) != 7) return "fail second minutes"
    if (title(null) != "none") return "fail null dialog"
    if (title(Dialog.Plain) != "plain") return "fail plain"
    if (title(Dialog.Titled) != "titled") return "fail titled"
    if (literal("abc") != 3 || literal("x") != -1 || literal(null) != -1) return "fail literal"
    return "OK"
}
