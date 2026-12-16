interface EngineConfigMarker

interface ServerEngineFactory<E : Any, C : EngineConfigMarker>

class BasicServerConfig : EngineConfigMarker

object CioEngine : ServerEngineFactory<Any, BasicServerConfig>

class ServerEnv(val name: String)

class ServerRootConfig(val id: Int)

class ServerApp {
    var route: String = ""
}

fun <E : Any, C : EngineConfigMarker> launchServer(
    factory: ServerEngineFactory<E, C>,
    port: Int = 8080,
    host: String = "0.0.0.0",
    watchPaths: List<String> = emptyList(),
    module: ServerApp.() -> Unit,
): String {
    val app = ServerApp()
    app.module()
    return "$port:$host:${watchPaths.size}:${app.route}"
}

fun <E : Any, C : EngineConfigMarker> launchServer(
    factory: ServerEngineFactory<E, C>,
    environment: ServerEnv,
    configure: C.() -> Unit = {},
    module: ServerApp.() -> Unit,
): String {
    val app = ServerApp()
    app.module()
    return "env:${environment.name}:${app.route}"
}

fun <E : Any, C : EngineConfigMarker> launchServer(
    factory: ServerEngineFactory<E, C>,
    rootConfig: ServerRootConfig,
    configure: C.() -> Unit = {},
): String = "root:${rootConfig.id}"

interface ClientEngineMarker

interface ClientEngineFactory<T : EngineConfigMarker>

class OkHttpConfig : EngineConfigMarker

object OkHttpEngine : ClientEngineFactory<OkHttpConfig>

class ClientBuilder<T : Any> {
    var label: String = ""
}

fun withClientEngine(
    engine: ClientEngineMarker,
    timeout: Long = 1000L,
    retries: Int = 1,
    block: ClientBuilder<*>.() -> Unit,
): String {
    val builder = ClientBuilder<Any>()
    builder.block()
    return "engine:$timeout:$retries:${builder.label}"
}

fun <T : EngineConfigMarker> withClientEngine(
    factory: ClientEngineFactory<T>,
    loader: String? = null,
    timeout: Long = 2000L,
    retries: Int = 2,
    block: ClientBuilder<T>.() -> Unit,
): String {
    val builder = ClientBuilder<T>()
    builder.block()
    return "factory:$loader:$timeout:$retries:${builder.label}"
}

val topPortServer = launchServer(CioEngine, 9090) { route = "port" }

val topEnvServer = launchServer(CioEngine, ServerEnv("prod")) { route = "env" }

val topFactoryClient = withClientEngine(OkHttpEngine) { label = "okhttp" }

fun inferredPortServer(serverPort: Int) = launchServer(CioEngine, serverPort) {
    route = "api-$serverPort"
}

fun inferredEngineClient(engine: ClientEngineMarker) = withClientEngine(engine) {
    label = "custom"
}

class Harness {
    val memberPort = launchServer(CioEngine, 7070) { route = "member" }

    fun memberFactory() = withClientEngine(OkHttpEngine) {
        label = "member-okhttp"
    }
}

fun takeAppReceiver(f: ServerApp.(String) -> String): String = ServerApp().f("hi")

fun inferredReceiver() = takeAppReceiver { suffix -> "$route:$suffix" }

inline fun <R> withTrailingDefault(fn: (Int) -> R, x: Int = 42): R = fn(x)

fun inferredPositionalDefault() = withTrailingDefault({ it + 1 })

fun overloadedDefault(fn: (Int) -> String, x: Int = 7): String = "def:${fn(x)}"

fun overloadedDefault(a: String, b: String): String = "$a:$b"

fun inferredOverloadedDefault() = overloadedDefault({ "n=$it" })

fun box(): String {
    if (topPortServer != "9090:0.0.0.0:0:port") return "topPort:$topPortServer"
    if (topEnvServer != "env:prod:env") return "topEnv:$topEnvServer"
    if (topFactoryClient != "factory:null:2000:2:okhttp") return "topFactory:$topFactoryClient"
    val portRes = inferredPortServer(8181)
    if (portRes != "8181:0.0.0.0:0:api-8181") return "inferredPort:$portRes"
    val customRes = inferredEngineClient(object : ClientEngineMarker {})
    if (customRes != "engine:1000:1:custom") return "inferredEngine:$customRes"
    val harness = Harness()
    if (harness.memberPort != "7070:0.0.0.0:0:member") return "memberPort:${harness.memberPort}"
    if (harness.memberFactory() != "factory:null:2000:2:member-okhttp") {
        return "memberFactory:${harness.memberFactory()}"
    }
    if (inferredReceiver() != ":hi") return "inferredReceiver:${inferredReceiver()}"
    if (inferredPositionalDefault() != 43) return "inferredPositionalDefault:${inferredPositionalDefault()}"
    if (inferredOverloadedDefault() != "def:n=7") return "inferredOverloadedDefault:${inferredOverloadedDefault()}"
    return "OK"
}
