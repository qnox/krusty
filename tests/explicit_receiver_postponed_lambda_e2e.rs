//! A receiver lambda of a call with an explicit receiver is analyzed under the call's own
//! inference variables, as one of a bare call is: `bus.subscribe { send(null); send(value) }`
//! solves its formal from the scope calls (here `String?`), so a later `mapNotNull { f(it) }`
//! sees the solved element type. The sources are compared with kotlinc's behavior.

use super::common;

const MEMBER: &str = "class Scope<T> { fun send(value: T) {} }\n\
    class Flow<T>(val scope: Scope<T>)\n\
    interface Listener { fun changed(event: String) }\n\
    class Bus { fun <L : Any, T> subscribe(listener: Scope<T>.() -> L): Flow<T> {\n\
    \x20 val scope = Scope<T>()\n\
    \x20 scope.listener()\n\
    \x20 return Flow(scope)\n\
    } }\n\
    fun <T, R : Any> Flow<T>.mapNotNull(transform: (T) -> R?): Flow<R> = Flow(Scope())\n\
    fun length(value: String?): Int? = value?.length\n\
    fun make(bus: Bus): Flow<Int> = bus.subscribe {\n\
    \x20 send(null)\n\
    \x20 object : Listener {\n\
    \x20   override fun changed(event: String) {\n\
    \x20     send(event)\n\
    \x20   }\n\
    \x20 }\n\
    }.mapNotNull { length(it) }\n\
    fun box(): String {\n\
    \x20 make(Bus())\n\
    \x20 return \"OK\"\n\
    }\n";

const EXTENSION: &str = "class Scope<T> { fun send(value: T) {} }\n\
    class Flow<T>(val scope: Scope<T>)\n\
    class Bus\n\
    fun <T> Bus.subscribe(listener: Scope<T>.() -> Unit): Flow<T> {\n\
    \x20 val scope = Scope<T>()\n\
    \x20 scope.listener()\n\
    \x20 return Flow(scope)\n\
    }\n\
    fun <T, R : Any> Flow<T>.mapNotNull(transform: (T) -> R?): Flow<R> = Flow(Scope())\n\
    fun length(value: String?): Int? = value?.length\n\
    fun make(bus: Bus): Flow<Int> = bus.subscribe {\n\
    \x20 send(null)\n\
    \x20 send(\"value\")\n\
    }.mapNotNull { length(it) }\n\
    fun box(): String {\n\
    \x20 make(Bus())\n\
    \x20 return \"OK\"\n\
    }\n";

/// A generic member of the receiver's class is selected before its lambda is analyzed.
#[test]
fn a_member_lambda_solves_the_member_formal_from_its_scope_calls() {
    common::expect_box_same_as_kotlinc(MEMBER, "ExplicitReceiverMemberScopeNull");
}

/// A source extension called with an explicit receiver is selected the same way.
#[test]
fn an_extension_lambda_solves_the_extension_formal_from_its_scope_calls() {
    common::expect_box_same_as_kotlinc(EXTENSION, "ExplicitReceiverExtensionScopeNull");
}

/// The declaration comes from a kotlinc-built dependency, as the intellij platform's does.
#[test]
fn a_dependency_extension_lambda_solves_its_formal_from_its_scope_calls() {
    const LIBRARY: &str = "package lib\n\
        class Scope<T> { fun send(value: T) {} }\n\
        class Flow<T>(val scope: Scope<T>)\n\
        class Bus\n\
        fun <T> Bus.subscribe(listener: Scope<T>.() -> Unit): Flow<T> {\n\
        \x20 val scope = Scope<T>()\n\
        \x20 scope.listener()\n\
        \x20 return Flow(scope)\n\
        }\n\
        fun <T, R : Any> Flow<T>.mapNotNull(transform: (T) -> R?): Flow<R> = Flow(Scope())\n";
    const MAIN: &str = "import lib.*\n\
        fun length(value: String?): Int? = value?.length\n\
        fun make(bus: Bus): Flow<Int> = bus.subscribe {\n\
        \x20 send(null)\n\
        \x20 send(\"value\")\n\
        }.mapNotNull { length(it) }\n\
        fun box(): String {\n\
        \x20 make(Bus())\n\
        \x20 return \"OK\"\n\
        }\n";
    assert_eq!(
        common::expect_box_run_against_kotlinc(LIBRARY, MAIN).as_deref(),
        Some("OK")
    );
}
