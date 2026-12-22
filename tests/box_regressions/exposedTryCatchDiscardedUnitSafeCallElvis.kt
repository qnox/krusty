class Conn(var state: String = "", val failClose: Boolean = false) {
    var iso: Int = 0
    var closed: Boolean = false
    fun close() {
        closed = true
        if (failClose) throw IllegalStateException("close-boom")
    }
}

class Db(var flag: Boolean = false, var nextFailClose: Boolean = false) {
    var lastConn: Conn? = null
    fun connector(): Conn = Conn(failClose = nextFailClose).also { lastConn = it }
}

class Tx(
    val db: Db,
    val setup: ((Conn, Tx) -> Unit)?,
    val outer: Conn?,
) {
    val connectionLazy = lazy(LazyThreadSafetyMode.NONE) {
        outer ?: db.connector().apply {
            try {
                setup?.invoke(this, this@Tx) ?: run {
                    if (db.flag) {
                        iso = 1
                    }
                }
            } catch (e: Exception) {
                try {
                    close()
                } catch (ce: Exception) {
                    e.addSuppressed(ce)
                }
                throw e
            }
        }
    }
}

fun box(): String {
    val db = Db(flag = true)
    val outer = Conn("outer;")
    if (Tx(db, null, outer).connectionLazy.value !== outer) return "outer"
    val defaultConn = Tx(db, null, null).connectionLazy.value
    if (defaultConn.iso != 1 || defaultConn.closed) return "default: ${defaultConn.iso}"
    db.flag = false
    val configured = Tx(db, { c, _ -> c.state += "configured;" }, null).connectionLazy.value
    if (configured.state != "configured;" || configured.iso != 0) {
        return "configured: ${configured.state}"
    }
    db.nextFailClose = true
    val caught = try {
        Tx(db, { _, _ -> throw IllegalStateException("setup-boom") }, null).connectionLazy.value
        return "no-throw"
    } catch (e: IllegalStateException) {
        e
    }
    if (caught.message != "setup-boom") return "msg: ${caught.message}"
    if (caught.suppressedExceptions.singleOrNull()?.message != "close-boom") return "suppressed"
    if (db.lastConn?.closed != true) return "not-closed"
    return "OK"
}
