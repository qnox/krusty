//! The message of a null cast names its target type the way kotlinc's own code does: a local class by
//! its declaration path (init blocks, lambdas and suspend lambdas included) and a type parameter by
//! the declaration that owns it, an anonymous object reading `<no name provided>`.
//!
//! PLATFORM-SPECIFIC: the text of a null-cast `NullPointerException` is the JVM's; kotlinc-native
//! gives no message and kotlinc-wasm throws a JS error, so these programs cannot be shared across
//! backends. Each expected string is the one kotlinc 2.5.0 and 2.4.21 print for the program.

use super::common;

fn run(source: &str, stem: &str) {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(source, stem, &[stdlib], Some(jdk.as_path())),
        "OK"
    );
}

#[test]
fn a_null_cast_to_a_local_class_names_its_declaration_path() {
    run(
        r#"// WITH_STDLIB
import kotlin.coroutines.*

interface Id

class Holder {
    var fromInit: String = ""

    init {
        class InInit : Id
        val missing: Id? = null
        try {
            missing as InInit
        } catch (e: NullPointerException) {
            fromInit = e.message!!
        }
    }

    fun inLambda(): String {
        val cast = { x: Id? ->
            class InLambda : Id
            x as InLambda
        }
        try {
            cast(null)
        } catch (e: NullPointerException) {
            return e.message!!
        }
        return "no exception"
    }

    fun inSuspendLambda(): String {
        var message = "no exception"
        val body: suspend () -> Unit = {
            class InSuspend : Id
            val missing: Id? = null
            try {
                missing as InSuspend
            } catch (e: NullPointerException) {
                message = e.message!!
            }
        }
        body.startCoroutine(Continuation(EmptyCoroutineContext) { it.getOrThrow() })
        return message
    }
}

fun box(): String {
    val holder = Holder()
    val prefix = "null cannot be cast to non-null type <root>.Holder."
    if (holder.fromInit != prefix + "InInit") return "init: " + holder.fromInit
    if (holder.inLambda() != prefix + "inLambda\$lambda\$0.InLambda") return "lambda: " + holder.inLambda()
    if (holder.inSuspendLambda() != prefix + "inSuspendLambda.<no name provided>.invokeSuspend.InSuspend") {
        return "suspend lambda: " + holder.inSuspendLambda()
    }
    return "OK"
}
"#,
        "NullCastMessageOfLocalClassNames",
    );
}

#[test]
fn a_null_cast_inside_an_object_expression_throws_for_a_generic_list() {
    run(
        r#"// WITH_STDLIB

interface Registry {
    fun <T : Any> list(source: Any?): List<T>
}

class Holder {
    fun make(): Registry {
        val registry = object : Registry {
            @Suppress("UNCHECKED_CAST")
            override fun <T : Any> list(source: Any?): List<T> = source as List<T>
        }
        return registry
    }
}

fun box(): String {
    val registry = Holder().make()
    if (registry.list<String>(listOf("a")) != listOf("a")) return "cast of a list"
    try {
        registry.list<String>(null)
        return "no exception"
    } catch (e: NullPointerException) {
        return "OK"
    }
}
"#,
        "NullCastMessageOfTypeParameterInLocalObject",
    );
}

#[test]
fn a_null_cast_to_a_type_parameter_of_an_anonymous_object_names_its_owner() {
    run(
        r#"// WITH_STDLIB

interface Registry {
    fun <T : Any> services(type: Class<T>): List<T>
}

class Holder {
    fun bound(): String {
        val registry = object : Registry {
            override fun <T : Any> services(type: Class<T>): List<T> = listOf(type.cast(null) as T)
        }
        return try {
            registry.services(String::class.java)
            "no exception"
        } catch (e: NullPointerException) {
            e.message!!
        }
    }
}

fun box(): String {
    val expected = "null cannot be cast to non-null type T of <root>.Holder.bound.<no name provided>.services"
    val actual = Holder().bound()
    return if (actual == expected) "OK" else actual
}
"#,
        "NullCastMessageOfTypeParameterOfAnonymousObject",
    );
}
