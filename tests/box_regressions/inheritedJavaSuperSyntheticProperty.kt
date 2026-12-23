// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: synthetic properties of inherited Java bean accessors are a JVM interop rule.

// MODULE: dep
// FILE: BaseParam.java
public class BaseParam {
    private String type = "baseType";
    private boolean ready = false;
    private String label = "baseLabel";

    public String getType() {
        return type;
    }

    public void setType(String value) {
        type = value;
    }

    public boolean isReady() {
        return ready;
    }

    public void setReady(boolean value) {
        ready = value;
    }

    public String getLabel() {
        return label;
    }
}

// FILE: MiddleParam.java
public class MiddleParam extends BaseParam {
    private String overriddenLabel = null;

    public void setLabel(String value) {
        overriddenLabel = value;
    }

    public String readOverriddenLabel() {
        return overriddenLabel;
    }
}

// MODULE: main(dep)
// FILE: LocalBase.java
public class LocalBase {
    private String tag = "localBase";

    public String getTag() {
        return tag;
    }

    public void setTag(String value) {
        tag = value;
    }
}

// FILE: LocalMiddle.java
public class LocalMiddle extends LocalBase {}

// FILE: Main.kt
private class LazyBox<T> {
    var cached: T? = null
    fun getOrBuild(build: () -> T): T {
        val current = cached
        if (current != null) return current
        val built = build()
        cached = built
        return built
    }
}

private class UastParamLike : MiddleParam() {
    private val typePart = LazyBox<String>()

    override fun getType(): String = typePart.getOrBuild { super.type }

    override fun getLabel(): String = "sub:" + super.label

    override fun isReady(): Boolean = !super.isReady

    fun mutateAndRead(): String {
        setReady(true)
        setLabel("updated")
        return "${super.isReady}:${super.label}:${readOverriddenLabel()}"
    }
}

private class LocalSub : LocalMiddle() {
    override fun getTag(): String = "sub:" + super.tag
}

fun box(): String {
    val param = UastParamLike()
    if (param.type != "baseType") return "Fail 1: ${param.type}"
    param.setType("customType")
    // Cached in typePart before setType, so overridden getType() keeps returning "baseType".
    if (param.type != "baseType") return "Fail 2: ${param.type}"
    if (param.label != "sub:baseLabel") return "Fail 3: ${param.label}"
    if (!param.isReady) return "Fail 4: ${param.isReady}"
    val mutated = param.mutateAndRead()
    if (mutated != "true:baseLabel:updated") return "Fail 5: $mutated"
    if (param.isReady) return "Fail 6: ${param.isReady}"

    val localSub = LocalSub()
    if (localSub.tag != "sub:localBase") return "Fail 7: ${localSub.tag}"
    localSub.setTag("next")
    if (localSub.tag != "sub:next") return "Fail 8: ${localSub.tag}"
    return "OK"
}
