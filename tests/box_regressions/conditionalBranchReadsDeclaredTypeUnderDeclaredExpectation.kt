// A smart-cast stable value that is a branch of a conditional whose expected type a declaration
// gave (a return type or a typed initializer) is read at its declared type: it needs no cast.
sealed interface Verdict
class Deny(val reason: String) : Verdict
class Allow(val id: Int) : Verdict

fun verdict(x: Int): Verdict = if (x > 0) Allow(x) else Deny("no")

fun denied(x: Int): Verdict? {
    val v: Verdict? = verdict(x)
    return if (v is Deny) v else null
}

fun allowed(x: Int): Verdict? {
    val v: Verdict? = verdict(x)
    val result: Verdict? = if (v is Allow) v else null
    return result
}

fun deniedByWhen(x: Int): Verdict? {
    val v: Verdict? = verdict(x)
    return when (v) {
        is Deny -> v
        else -> null
    }
}

fun allowedByWhen(x: Int): Verdict? {
    val v: Verdict? = verdict(x)
    val result: Verdict? = when {
        v is Allow -> v
        else -> null
    }
    return result
}

fun pick(v: Verdict?): Verdict? = if (v is Allow) v else null

fun pickByWhen(v: Verdict?): Verdict? = when {
    v is Allow -> v
    else -> null
}

fun box(): String {
    if ((denied(-1) as? Deny)?.reason != "no") return "denied"
    if (denied(1) != null) return "denied-null"
    if ((allowed(5) as? Allow)?.id != 5) return "allowed"
    if (allowed(-5) != null) return "allowed-null"
    if ((deniedByWhen(-1) as? Deny)?.reason != "no") return "deniedByWhen"
    if (deniedByWhen(1) != null) return "deniedByWhen-null"
    if ((allowedByWhen(5) as? Allow)?.id != 5) return "allowedByWhen"
    if (allowedByWhen(-5) != null) return "allowedByWhen-null"
    if ((pick(Allow(1)) as? Allow)?.id != 1) return "pick"
    if (pick(Deny("no")) != null) return "pick-null"
    if ((pickByWhen(Allow(2)) as? Allow)?.id != 2) return "pickByWhen"
    if (pickByWhen(Deny("no")) != null) return "pickByWhen-null"
    return "OK"
}
