//! kotlinc's frontend plugins running as their own jars in krusty's plugin host, where krusty's
//! frontend asks their FIR extensions what its native passes would decide themselves. Every class
//! krusty emits must equal kotlinc's byte for byte, and `box()` must return `OK`.

use super::assignment_program;
use super::box_jvm_compile::{compile_box_case, HOSTED_PLUGINS, PLUGIN_ARGS};
use super::common;
use super::compiler_plugin_reference::{
    classes_in, kotlinc_plugin_jar, plugin_switches, PluginFixture,
};
use super::sam_with_receiver_program;
use krusty_plugin_api::fir::{FirQueryPlugin, FunctionTypeKind, ModuleHeaders};
use krusty_plugin_api::ir::ClassName;
use krusty_plugin_api::ModuleIrRefusal;
use std::path::PathBuf;

/// One program compiled by both compilers with the plugin `jar`, krusty running it in its host.
struct Hosted<'a> {
    fixture: &'a str,
    jar: &'a str,
    plugin_id: &'a str,
    option: &'a str,
    program: &'a str,
    library: Option<PathBuf>,
}

impl Hosted<'_> {
    fn matches_kotlinc(self) {
        let Hosted {
            fixture,
            jar,
            plugin_id,
            option,
            program,
            library,
        } = self;
        let arguments = format!(
            "-Xplugin={} -P plugin:{plugin_id}:{option}",
            kotlinc_plugin_jar(jar).display()
        );
        // Both compilers read the same file: the directives are comments to kotlinc, and they count
        // in the line numbers.
        let source = format!("{HOSTED_PLUGINS}\n{PLUGIN_ARGS} {arguments}\n{program}");
        let library: Vec<PathBuf> = library.into_iter().collect();
        let reference = PluginFixture::new(fixture).kotlinc(
            "main",
            &[("Main.kt", &source)],
            &library,
            &plugin_switches(jar, plugin_id, &[option]),
        );
        let mut classpath = vec![common::stdlib_jar()];
        classpath.extend(library);

        let jdk = common::jdk_modules();
        let compiled = compile_box_case(&source, "Main", &classpath, Some(&jdk), &|_| {})
            .unwrap_or_else(|failure| panic!("krusty rejected the program: {failure:?}"));

        let mut actual = compiled.flat;
        actual.sort_by(|left, right| left.0.cmp(&right.0));
        let expected = classes_in(&reference);
        assert_eq!(
            actual.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            expected.iter().map(|(name, _)| name).collect::<Vec<_>>(),
            "krusty emitted a different class set"
        );
        for ((name, actual), (_, expected)) in actual.iter().zip(&expected) {
            assert!(actual == expected, "{name}.class differs from kotlinc's");
        }
        let box_class = common::find_box_class(&actual).expect("a class declaring box()");
        assert_eq!(
            common::run_box(&actual, &box_class, &classpath).as_deref(),
            Some("OK")
        );
    }
}

/// sam-with-receiver's `FirSamConversionTransformer`, over Java and Kotlin interfaces: the classpath
/// ones and the module's own.
#[test]
fn a_hosted_sam_conversion_transformer_gives_the_receiver_like_kotlinc() {
    Hosted {
        fixture: "hosted-sam-with-receiver",
        jar: "sam-with-receiver-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.samWithReceiver",
        option: "annotation=j.WithReceiver",
        program: sam_with_receiver_program::MAIN,
        library: Some(sam_with_receiver_program::java_library()),
    }
    .matches_kotlinc();
}

/// assignment's `FirAssignExpressionAlterer` over the module's own annotated classes, their
/// supertypes included.
#[test]
fn a_hosted_assignment_alterer_calls_assign_like_kotlinc() {
    Hosted {
        fixture: "hosted-assignment",
        jar: "assignment-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.assignment",
        option: "annotation=k.Assignable",
        program: assignment_program::KOTLIN_MAIN,
        library: None,
    }
    .matches_kotlinc();
}

/// The same alterer over a classpath class: a final Java field and a getter without a setter.
#[test]
fn a_hosted_assignment_alterer_reaches_java_declarations_like_kotlinc() {
    Hosted {
        fixture: "hosted-assignment-java",
        jar: "assignment-compiler-plugin.jar",
        plugin_id: "org.jetbrains.kotlin.assignment",
        option: "annotation=j.Assign",
        program: assignment_program::JAVA_MAIN,
        library: Some(assignment_program::java_library()),
    }
    .matches_kotlinc();
}

/// Records what the frontend asks about assignments.
#[derive(Debug, Default)]
struct AskedAlterations(std::sync::Mutex<Vec<(String, bool)>>);

impl FirQueryPlugin for AskedAlterations {
    fn sources(&self, _module: &ModuleHeaders) -> Result<(), ModuleIrRefusal> {
        Ok(())
    }

    fn function_type_kinds(&self) -> Result<Vec<FunctionTypeKind>, ModuleIrRefusal> {
        Ok(Vec::new())
    }

    fn sam_takes_receiver(&self, _converted: &ClassName) -> Result<bool, ModuleIrRefusal> {
        Ok(false)
    }

    fn alters_assignment(
        &self,
        target: &ClassName,
        writable: bool,
    ) -> Result<bool, ModuleIrRefusal> {
        let class = target.classes.last().expect("a class has a name").clone();
        self.0
            .lock()
            .expect("no thread panics while it records")
            .push((class, writable));
        Ok(false)
    }
}

/// The frontend's diagnostics for `src` over the stdlib and the JDK, with `plugin` answering as the
/// hosted FIR extensions.
fn front_end_diagnostics_with_query_plugin(
    src: &str,
    plugin: std::sync::Arc<dyn krusty_plugin_api::fir::FirQueryPlugin>,
) -> Vec<String> {
    let cp = [common::stdlib_jar()];
    let jdk = common::jdk_modules();
    common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(&cp, Some(jdk.as_path()));
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp).expect("JVM provider initialization"),
        );
        let provider = krusty::frontend::PlatformProvider::new(
            krusty::compilation_target::CompilationTarget::Jvm,
            platform,
        )
        .with_native_plugins(
            krusty::plugins::registry::NativePlugins::default().with_query_plugin(plugin),
        );
        let inputs = [krusty::frontend::SourceInput::kotlin(src)];
        let mut diags = krusty::diag::DiagSink::new();
        let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
            &inputs,
            provider,
            &krusty::features::Session::from(krusty::features::LangFeatures::from_environment()),
            |_, _| {},
            &mut diags,
        );
        let _ = krusty::compiler::check_frontend_only(analysis, &mut diags);
        diags
            .diags
            .iter()
            .map(|d| {
                d.message(krusty::diag::DiagnosticNames::Hidden)
                    .into_owned()
            })
            .collect()
    })
}

/// kotlinc offers its assignment alterers a `var` as it does a `val`, so krusty asks about every
/// kind of property write; an alterer's change of a `var` is then refused, not passed over.
#[test]
fn the_hosted_alterers_are_offered_every_kind_of_var_assignment() {
    const PROGRAM: &str = "\
class Local
class Member
class Implicit
class TopLevel
class Extension
class Shared
class Fixed

class Holder {
    var member = Member()
    var implicit = Implicit()
    val fixed = Fixed()

    fun write() {
        implicit = Implicit()
    }

    companion object {
        var shared = Shared()
    }
}

var top = TopLevel()

var Holder.extended: Extension
    get() = Extension()
    set(value) {}

fun test(holder: Holder) {
    var local = Local()
    local = Local()
    holder.member = Member()
    holder.extended = Extension()
    Holder.shared = Shared()
    top = TopLevel()
    holder.fixed = Fixed()
}
";
    let asked = std::sync::Arc::new(AskedAlterations::default());
    let plugin: std::sync::Arc<dyn FirQueryPlugin> = asked.clone();
    let diagnostics = front_end_diagnostics_with_query_plugin(PROGRAM, plugin);
    assert_eq!(diagnostics, ["'val' cannot be reassigned."]);
    let mut questions = asked
        .0
        .lock()
        .expect("no thread panics while it records")
        .clone();
    questions.sort();
    let expected = [
        ("Extension", true),
        ("Fixed", false),
        ("Implicit", true),
        ("Local", true),
        ("Member", true),
        ("Shared", true),
        ("TopLevel", true),
    ]
    .map(|(class, writable)| (class.to_string(), writable));
    assert_eq!(questions, expected);
}

/// Registers one function type kind: `p.Marked` makes a function type a `p.internal.MarkedFunction`.
#[derive(Debug)]
struct MarkedKind;

impl FirQueryPlugin for MarkedKind {
    fn sources(&self, _module: &ModuleHeaders) -> Result<(), ModuleIrRefusal> {
        Ok(())
    }

    fn function_type_kinds(&self) -> Result<Vec<FunctionTypeKind>, ModuleIrRefusal> {
        let class = |package: &str, name: &str| ClassName {
            package: package.to_string(),
            classes: vec![name.to_string()],
        };
        Ok(vec![FunctionTypeKind {
            annotation: class("p", "Marked"),
            classifier_prefix: class("p.internal", "MarkedFunction"),
        }])
    }

    fn sam_takes_receiver(&self, _converted: &ClassName) -> Result<bool, ModuleIrRefusal> {
        Ok(false)
    }

    fn alters_assignment(
        &self,
        _target: &ClassName,
        _writable: bool,
    ) -> Result<bool, ModuleIrRefusal> {
        Ok(false)
    }
}

/// A function type written with a registered kind's annotation is a type of that kind, unrelated to
/// other function types: kotlinc with the Compose plugin reports these for `@Composable`.
#[test]
fn a_written_function_type_takes_the_kind_its_annotation_names() {
    const PROGRAM: &str = "\
package p

@Target(AnnotationTarget.TYPE)
annotation class Marked

typealias Block = @Marked () -> Unit

fun parameter(c: @Marked () -> Unit) {
    val plain: () -> Unit = c
}

fun receiver(c: @Marked Int.(String) -> Unit) {
    val plain: Int = c
}

fun aliased(c: Block) {
    val plain: Int = c
}

fun nullable(c: (@Marked () -> Unit)?) {
    val plain: Int = c
}

fun local(c: @Marked () -> Unit) {
    val same: @Marked () -> Unit = c
    val function: Function<Unit> = same
    val any: Any = same
    same()
}

class Holder(val held: @Marked () -> Unit) {
    fun read(): Int = held
}
";
    assert_eq!(
        front_end_diagnostics_with_query_plugin(PROGRAM, std::sync::Arc::new(MarkedKind)),
        [
            "initializer type mismatch: expected '() -> Unit', actual 'MarkedFunction0<Unit>'.",
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction2<Int, String, Unit>'.",
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction0<Unit>'.",
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction0<Unit>?'.",
            "return type mismatch: expected 'Int', actual 'MarkedFunction0<Unit>'.",
        ]
    );
}

/// The kind is part of the type: it keeps two overloads apart, and it survives the approximation of
/// a captured type argument.
#[test]
fn a_rebuilt_function_type_keeps_its_kind() {
    const PROGRAM: &str = "\
package p

@Target(AnnotationTarget.TYPE)
annotation class Marked

fun over(block: () -> Unit) {}
fun over(block: @Marked () -> Unit) {}

class Holder<T> {
    fun get(): @Marked () -> T = TODO()
}

fun captured(holder: Holder<*>) {
    val plain: Int = holder.get()
    val block = holder.get()
    val approximated: Int = block
}
";
    assert_eq!(
        front_end_diagnostics_with_query_plugin(PROGRAM, std::sync::Arc::new(MarkedKind)),
        [
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction0<CapturedType(*)>'.",
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction0<Any?>'.",
        ]
    );
}

/// The kind is part of an override's signature, and a diagnostic names it.
#[test]
fn an_override_keeps_the_kind_of_a_function_type() {
    const PROGRAM: &str = "\
package p

@Target(AnnotationTarget.TYPE)
annotation class Marked

interface Taker {
    fun take(block: @Marked () -> Unit)
}

abstract class Wrong : Taker {
    override fun take(block: () -> Unit) {}
}
";
    assert_eq!(
        front_end_diagnostics_with_query_plugin(PROGRAM, std::sync::Arc::new(MarkedKind)),
        [
            "'take' overrides nothing. Potential signatures for overriding:\nfun take(block: MarkedFunction0<Unit>): Unit",
        ]
    );
}

/// A lambda takes the kind of the function type it is expected to have, or the one its own
/// annotation names.
#[test]
fn a_lambda_takes_a_function_type_kind() {
    const PROGRAM: &str = "\
package p

@Target(AnnotationTarget.TYPE, AnnotationTarget.EXPRESSION)
annotation class Marked

fun take(block: @Marked () -> Unit) {}
fun ret(): @Marked () -> Unit = {}

fun test(flag: Boolean) {
    take {}
    take({})
    val a: @Marked () -> Unit = {}
    val b: @Marked (Int) -> String = { it.toString() }
    val c: @Marked () -> Unit = if (flag) ({}) else ({})
    val i: Int = a
    var v: @Marked () -> Unit = a
    v = {}
    val d: Int = @Marked {}
}
";
    assert_eq!(
        front_end_diagnostics_with_query_plugin(PROGRAM, std::sync::Arc::new(MarkedKind)),
        [
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction0<Unit>'.",
            "initializer type mismatch: expected 'Int', actual 'MarkedFunction0<Unit>'.",
        ]
    );
}
