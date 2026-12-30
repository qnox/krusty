// The value a conditional is assigned decides what its variable is smart cast to afterwards, and
// its branches are still read at the declared type of the assignment target: a smart-cast branch
// needs no cast, and the variable keeps the smart cast of the branches' own types.
sealed interface Verdict
class Deny(val reason: String) : Verdict
class Allow(val id: Int) : Verdict

fun assigned(seed: String?): String {
    var current: String? = seed
    current = if (current == null) "bar" else current
    return current
}

fun assignedByWhen(seed: String?): String {
    var current: String? = seed
    current = when {
        current == null -> "bar"
        else -> current
    }
    return current
}

fun denied(v: Verdict?): Verdict? {
    var out: Verdict? = null
    out = if (v is Deny) v else null
    return out
}

fun deniedByWhen(v: Verdict?): Verdict? {
    var out: Verdict? = null
    out = when (v) {
        is Deny -> v
        else -> null
    }
    return out
}

fun box(): String {
    if (assigned(null) != "bar") return "assigned-null"
    if (assigned("x") != "x") return "assigned"
    if (assignedByWhen(null) != "bar") return "assignedByWhen-null"
    if (assignedByWhen("y") != "y") return "assignedByWhen"
    if ((denied(Deny("no")) as? Deny)?.reason != "no") return "denied"
    if (denied(Allow(1)) != null) return "denied-null"
    if ((deniedByWhen(Deny("no")) as? Deny)?.reason != "no") return "deniedByWhen"
    if (deniedByWhen(Allow(1)) != null) return "deniedByWhen-null"
    return "OK"
}
