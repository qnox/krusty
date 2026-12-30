//! The assignment programs and their Java declarations, shared by the suites that compile them with
//! krusty's native pass and with kotlinc's plugin in the plugin host.

use std::path::PathBuf;

use super::common;

/// Java declarations, built by javac for both compilers: an annotated `Text` with a member
/// `assign`, and a `Form` exposing one as a final field and one through a getter alone.
pub fn java_library() -> PathBuf {
    let sources = [
        (
            "Assign.java",
            "package j;\n\
             @java.lang.annotation.Retention(java.lang.annotation.RetentionPolicy.RUNTIME)\n\
             public @interface Assign {}\n",
        ),
        (
            "Text.java",
            "package j;\n\
             @Assign\n\
             public class Text {\n\
             \x20   public String value = \"\";\n\
             \x20   public void assign(String value) { this.value = value; }\n\
             }\n",
        ),
        (
            "Form.java",
            "package j;\n\
             public final class Form {\n\
             \x20   public final Text title = new Text();\n\
             \x20   public static final Text SHARED = new Text();\n\
             \x20   private final Text label = new Text();\n\
             \x20   public Text getLabel() { return label; }\n\
             }\n",
        ),
    ]
    .map(|(name, text)| (name.to_string(), text.to_string()));
    common::javac_compile(&sources, &[])
        .map(|(dir, _)| dir)
        .expect("javac compiles the Java declarations")
}

pub const KOTLIN_MAIN: &str = r#"package k

annotation class Assignable

@Assignable class Prop { var v = ""; fun assign(value: String) { v += value } }

@Assignable open class Base { var log = "" }
class Child : Base()
fun Base.assign(value: Int) { log += value }

@Assignable interface Settable
class Impl : Settable { var v = "" }
fun Settable.assign(value: Char) { (this as Impl).v += value }

val top = Prop()

object Config { val p = Prop() }

class Holder {
    val p = Prop()
    val c = Child()
    val s: Settable = Impl()
    var q = Prop()
    init { p = "init" }
    companion object { val shared = Prop() }
}

fun Holder.fill() { p = "ext"; c = 4 }

fun scoped(h: Holder) { with(h) { p = "with"; s = 'y' } }

fun box(): String {
    top = "a"
    k.top = "b"
    Config.p = "c"
    Holder.shared = "d"
    val h = Holder()
    h.p = "b"
    h.fill()
    h.c = 5
    h.s = 'x'
    scoped(h)
    h.q = Prop()
    if (top.v != "ab") return "top=${top.v}"
    if (Config.p.v + Holder.shared.v != "cd") return "qualified=${Config.p.v}${Holder.shared.v}"
    if (h.p.v != "initbextwith") return "member=${h.p.v}"
    if (h.c.log != "45") return "supertype=${h.c.log}"
    val impl = h.s as Impl
    if (impl.v != "xy") return "interface=${impl.v}"
    return "OK"
}
"#;

pub const JAVA_MAIN: &str = r#"import j.*

fun box(): String {
    val form = Form()
    form.title = "title"
    form.label = "label"
    Form.SHARED = "shared"
    if (Form.SHARED.value != "shared") return "static=${Form.SHARED.value}"
    if (form.title.value != "title") return "field=${form.title.value}"
    if (form.label.value != "label") return "getter=${form.label.value}"
    return "OK"
}
"#;

/// Safe writes, and `val`s selected past an explicit receiver.
pub const GUARDED_AND_SELECTED_MAIN: &str = r#"package k

annotation class VC

@VC
class P(var v: String) {
    fun assign(value: String) {
        v = value
    }
}

class Task(val input: P)

class Box<T>(val content: T)

object Single {
    val input = P("Fail")
}

class WithCompanion {
    companion object {
        val input = P("Fail")
    }
}

val top = P("Fail")

val Task.ext: P get() = input

class Scope {
    val Task.member: P get() = input
    fun run(t: Task) {
        t.member = "member"
    }
}

enum class E {
    A;

    val input = P("Fail")
}

var evaluations = 0

fun next(t: Task?): Task? {
    evaluations++
    return t
}

fun safeWrites(): String {
    var values = 0
    fun value(): String {
        values++
        return "safe"
    }
    val none: Task? = null
    next(none)?.input = value()
    if (values != 0 || evaluations != 1) return "Fail: $values $evaluations"
    val some: Task? = Task(P("Fail"))
    next(some)?.input = value()
    if (values != 1 || evaluations != 2) return "Fail: $values $evaluations"
    some?.input = value()
    some?.ext = some!!.input.v + "-ext"
    return some!!.input.v
}

fun localClasses(): String {
    class Local(val input: P) {
        fun own(): String {
            input = "own"
            this.input = input.v + "-this"
            return input.v
        }
    }
    val local = Local(P("Fail"))
    local.input = "local"
    if (local.input.v != "local") return "Fail: ${local.input.v}"
    val maybe: Local? = local
    maybe?.input = "maybe"
    if (local.input.v != "maybe") return "Fail: ${local.input.v}"
    val anonymous = object {
        val input = P("Fail")
    }
    anonymous.input = "anonymous"
    if (anonymous.input.v != "anonymous") return "Fail: ${anonymous.input.v}"
    return local.own()
}

fun box(): String {
    val task = Task(P("Fail"))
    task.ext = "ext"
    if (task.input.v != "ext") return "Fail ext"
    Scope().run(task)
    if (task.input.v != "member") return "Fail member"
    Box(task).content.input = "generic"
    if (task.input.v != "generic") return "Fail generic"
    Single.input = "single"
    if (Single.input.v != "single") return "Fail single"
    WithCompanion.input = "companion"
    if (WithCompanion.input.v != "companion") return "Fail companion"
    top = "top"
    if (top.v != "top") return "Fail top"
    E.A.input = "entry"
    if (E.A.input.v != "entry") return "Fail entry"
    with(task) {
        input = "implicit"
    }
    if (task.input.v != "implicit") return "Fail implicit"
    if (safeWrites() != "safe-ext") return "Fail: ${safeWrites()}"
    if (localClasses() != "own-this") return "Fail: ${localClasses()}"
    return "OK"
}
"#;
