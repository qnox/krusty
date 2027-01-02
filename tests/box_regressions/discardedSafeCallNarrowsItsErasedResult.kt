class Session {
    private val values = HashMap<String, Any>()
    fun <T : Any> put(key: String, value: T): T {
        values[key] = value
        return value
    }
    suspend fun <T : Any> putLater(key: String, value: T): T = put(key, value)
    fun size(): Int = values.size
}

class Info(val name: String)

fun statement(session: Session?, info: Info) {
    session?.put("info", info)
    println("after")
}

fun inAlso(session: Session?, id: String): String = id.also { session?.put("id", it) }

fun inLet(session: Session?, id: String) {
    id.let { session?.put("id", it) }
    println("after")
}

fun chained(session: Session?, info: Info?) {
    info?.let { session?.put("info", it) }
    println("after")
}

fun scalar(session: Session?) {
    session?.put("n", 1)
    println("after")
}

fun asValue(session: Session?, info: Info): Info? = session?.put("info", info)

suspend fun suspending(session: Session?, info: Info) {
    session?.putLater("info", info)
    println("after")
}

fun box(): String {
    val session = Session()
    statement(session, Info("a"))
    if (inAlso(session, "b") != "b") return "fail also"
    inLet(session, "c")
    chained(session, Info("d"))
    scalar(session)
    statement(null, Info("e"))
    if (asValue(session, Info("f"))?.name != "f") return "fail value"
    return if (session.size() == 3) "OK" else "fail ${session.size()}"
}
