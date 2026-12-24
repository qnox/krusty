// The left of `?:` over a nullable type parameter is `T & Any`, so a generic call that needs a
// non-null argument accepts it once the right side leaves the scope.
class ApplicationCall {
    var seen = ""
}
class Status(val v: Int) {
    companion object { val NotFound = Status(404) }
}
class Repo<E>(private val items: Map<String, E>) {
    fun get(id: String): E? = items[id]
}

inline fun <reified T : Any> ApplicationCall.respond(message: T) { seen += "item:" + T::class.simpleName }
fun ApplicationCall.respond(status: Status) { seen += "status:" + status.v }

inline fun <reified E> serve(call: ApplicationCall, repository: Repo<E>, id: String) {
    val item = repository.get(id) ?: return call.respond(Status.NotFound)
    call.respond(item)
}

fun box(): String {
    val repository = Repo(mapOf("a" to "text"))
    val call = ApplicationCall()
    serve(call, repository, "a")
    serve(call, repository, "b")
    return if (call.seen == "item:String" + "status:404") "OK" else call.seen
}
