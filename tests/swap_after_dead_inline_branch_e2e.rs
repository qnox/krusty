//! A library inline function whose branch is dead for the call's argument type leaves a protected
//! range with no instruction in the caller's body, and its handler starts with no catch store.
//! kotlinc's temporary-variable pass only looks for a catch store at a handler's start, so it still
//! folds `astore t; aload receiver; aload t` into `aload receiver; swap` later in the same body,
//! as it does without the dead branch.

use super::common;

const LIBRARY: &str = "import kotlin.reflect.KClass
import kotlin.reflect.KType
import kotlin.reflect.typeOf

class TypeInfo(val type: KClass<*>, val kotlinType: KType?)

inline fun <reified T> typeInfo(): TypeInfo {
    val kotlinType = try { typeOf<T>() } catch (_: Throwable) { null }
    return TypeInfo(T::class, kotlinType)
}

abstract class Outgoing

class RequestBuilder {
    var contentType: String? = null
    var body: Any? = null
    var bodyType: TypeInfo? = null
}

fun RequestBuilder.contentType(type: String) {
    contentType = type
}

inline fun <reified T> RequestBuilder.setBody(value: T) {
    when (value) {
        null -> {
            body = Unit
            bodyType = typeInfo<T>()
        }
        is Outgoing -> {
            body = value
            bodyType = null
        }
        else -> {
            body = value
            bodyType = typeInfo<T>()
        }
    }
}

class Call {
    suspend fun bodyNullable(info: TypeInfo): Any? = info.type
}

class Response(val call: Call)

suspend inline fun <reified T> Response.body(): T = call.bodyNullable(typeInfo<T>()) as T

class Client {
    suspend fun execute(builder: RequestBuilder): Response = Response(Call())
}

suspend inline fun Client.patch(url: String, block: RequestBuilder.() -> Unit): Response {
    val builder = RequestBuilder()
    builder.block()
    return execute(builder)
}
";

const DEPENDENT: &str = "@JvmInline
value class Payload(val v: String)

class Reply(val a: Int)

class Api(private val client: Client) {
    suspend fun update(id: String, request: Payload): Reply {
        val url = \"base/$id\"
        return client.patch(url) {
            contentType(\"json\")
            setBody(request)
        }
            .body()
    }
}
";

#[test]
fn a_dead_inline_branch_leaves_the_store_load_swap_fold_to_the_rest_of_the_body() {
    let classes =
        common::classes_against_kotlinc_lib("Dependent", &[("Library.kt", LIBRARY)], DEPENDENT)
            .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
