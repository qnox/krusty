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
    if (form.title.value != "title") return "field=${form.title.value}"
    if (form.label.value != "label") return "getter=${form.label.value}"
    return "OK"
}
"#;
