// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: Java bean accessors are JVM declarations. getServerInfo() and getVersion() are the properties serverInfo and version.

// FILE: ProtocolSince.java
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Retention(RetentionPolicy.CLASS)
@Target({ElementType.CONSTRUCTOR, ElementType.FIELD, ElementType.METHOD, ElementType.TYPE})
public @interface ProtocolSince {
    String value();
}

// FILE: NonNull.java
import java.lang.annotation.ElementType;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.lang.annotation.Target;

@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.FIELD, ElementType.METHOD, ElementType.PARAMETER, ElementType.TYPE_PARAMETER})
public @interface NonNull {}

// FILE: ServerInfo.java
@ProtocolSince("3.15.0")
public class ServerInfo {
    @NonNull
    private String name;
    private String version;

    public ServerInfo() {
    }

    public ServerInfo(@NonNull String name, String version) {
        this.name = name;
        this.version = version;
    }

    @NonNull
    public String getName() {
        return this.name;
    }

    public void setName(@NonNull String name) {
        this.name = name;
    }

    public String getVersion() {
        return this.version;
    }

    public void setVersion(String version) {
        this.version = version;
    }
}

// FILE: InitializeResult.java
public class InitializeResult {
    @NonNull
    private String capabilities;
    @ProtocolSince("3.15.0")
    private ServerInfo serverInfo;

    public InitializeResult() {
    }

    public InitializeResult(@NonNull String capabilities, ServerInfo serverInfo) {
        this.capabilities = capabilities;
        this.serverInfo = serverInfo;
    }

    @NonNull
    public String getCapabilities() {
        return this.capabilities;
    }

    public void setCapabilities(@NonNull String capabilities) {
        this.capabilities = capabilities;
    }

    @ProtocolSince("3.15.0")
    public ServerInfo getServerInfo() {
        return this.serverInfo;
    }

    @ProtocolSince("3.15.0")
    public void setServerInfo(ServerInfo serverInfo) {
        this.serverInfo = serverInfo;
    }
}

// FILE: main.kt
interface ServerListener {
    fun serverInitialized(params: InitializeResult) {}
}

class Client {
    var seen: String? = null

    val listener: ServerListener = object : ServerListener {
        override fun serverInitialized(params: InitializeResult) {
            super.serverInitialized(params)
            seen = params.serverInfo?.version
        }
    }
}

fun box(): String {
    val missing = InitializeResult()
    if (missing.serverInfo?.version != null) return "fail missing"
    val params = InitializeResult("caps", ServerInfo("Ruff", "1"))
    val client = Client()
    client.listener.serverInitialized(params)
    val version = params.serverInfo?.version
    return if (version == "1" && client.seen == "1" && params.serverInfo?.name == "Ruff") "OK" else "fail $version ${client.seen}"
}
