//! Kotlin scripts (`.kts`) compile to the same class files as kotlinc's: a class named after the
//! file that extends the script template, runs the script's statements in its constructor, keeps the
//! value of a final expression in `$$result`, and gets a `main` that runs it.

use super::common;

/// Both compilers build `sources` as one module and every class they write is byte-identical.
fn assert_module_matches_kotlinc(sources: &[(&str, &str)]) {
    let classes = common::classes_against_kotlinc_module(sources);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

fn assert_script_matches_kotlin(name: &str, source: &str) {
    assert_module_matches_kotlinc(&[(name, source)]);
}

#[test]
fn statements_run_in_the_script_constructor_like_kotlinc() {
    assert_script_matches_kotlin(
        "hello.kts",
        "// greeting\n\
         val greeting = \"hello\"\n\
         println(greeting)\n\
         if (greeting.length > 3) println(greeting.length)\n",
    );
}

#[test]
fn script_members_and_nested_classes_compile_like_kotlinc() {
    assert_script_matches_kotlin(
        "members.kts",
        "class First(val s: String)\n\
         var count = 0\n\
         fun bump(by: Int): Int {\n\
         \x20   count += by\n\
         \x20   return count\n\
         }\n\
         class Second(val first: First)\n\
         val total = bump(2) + Second(First(\"x\")).first.s.length\n\
         val text get() = \"$count\"\n",
    );
}

#[test]
fn template_members_are_read_through_the_template_like_kotlinc() {
    assert_script_matches_kotlin(
        "params.kts",
        "val x = 1\n\
         fun g() = x + 1\n\
         println(args.size)\n\
         fun f() = args.size + g() + hashCode()\n\
         println(f())\n",
    );
}

#[test]
fn a_final_expression_is_the_script_result_like_kotlinc() {
    assert_script_matches_kotlin("result.kts", "val a = 2\na * 21\n");
    assert_script_matches_kotlin("counter.kts", "var x = 0\nx++\nx++\n");
    assert_script_matches_kotlin("nullable.kts", "val s: String? = null\ns?.length\n");
}

#[test]
fn a_final_statement_without_a_value_keeps_no_result_like_kotlinc() {
    assert_script_matches_kotlin("unit.kts", "val a = 2\nprintln(a)\n");
    assert_script_matches_kotlin("branch.kts", "val c = args.isEmpty()\nif (c) 1\n");
    assert_script_matches_kotlin("assignment.kts", "var a = 2\nif (true) {\n    a = 3\n}\n");
    assert_script_matches_kotlin(
        "throws.kts",
        "val a = 2\nthrow IllegalStateException(\"$a\")\n",
    );
}

#[test]
fn local_functions_follow_the_script_main_like_kotlinc() {
    assert_script_matches_kotlin(
        "local.kts",
        "var x: Int = 0\n\
         \n\
         if (true) {\n\
         \x20   fun foo(y: Int) = y + 20\n\
         \x20   x = foo(9)\n\
         }\n\
         \n\
         val rv = x\n",
    );
}

#[test]
fn a_declared_main_replaces_the_generated_one_like_kotlinc() {
    assert_script_matches_kotlin(
        "declared.kts",
        "fun main(): Int = 2\n\
         val rv = main()\n",
    );
}

#[test]
fn an_inline_script_function_compiles_like_kotlinc() {
    assert_script_matches_kotlin(
        "inlined.kts",
        "inline fun foo(l: (Int) -> Int): Int = l(1)\n\
         fun bar(p: Int): Int = p + 1\n\
         val rv = foo { x -> bar(x) }\n",
    );
}

#[test]
fn an_inline_constructor_parameter_inside_a_script_class_is_rejected_like_kotlinc() {
    common::assert_errors_match_kotlinc(
        &[(
            "bad_inline_ctor_param.kts",
            "class Bad(inline val x: Int)\n",
        )],
        &[],
    );
}

#[test]
fn delegated_script_properties_have_no_dispatch_receiver_like_kotlinc() {
    assert_script_matches_kotlin(
        "delegated.kts",
        "import kotlin.reflect.KProperty\n\
         \n\
         class Delegate {\n\
         \x20   operator fun getValue(t: Any?, p: KProperty<*>): Int = 3\n\
         }\n\
         \n\
         val prop: Int by Delegate()\n\
         val reference = ::prop\n\
         val x = prop + reference.get()\n",
    );
}

#[test]
fn a_mutable_script_property_reference_captures_the_script_like_kotlinc() {
    let classes = common::classes_against_kotlinc_module(&[(
        "receiver.kts",
        "var value = \"O\"\n\
         val reference = ::value\n\
         reference.set(reference.get() + \"K\")\n\
         check(value == \"OK\")\n",
    )]);
    let receiver_shape = |bytes: &[u8]| {
        let carrier =
            krusty::jvm::classreader::parse_class(bytes).expect("reference carrier class");
        let fields = carrier
            .fields
            .into_iter()
            .map(|field| (field.name, field.descriptor))
            .collect::<Vec<_>>();
        let constructor = carrier
            .methods
            .into_iter()
            .find(|method| method.name == "<init>")
            .expect("reference carrier constructor");
        (fields, constructor.descriptor)
    };
    let name = "Receiver$reference$1";
    assert_eq!(
        receiver_shape(&classes.krusty[name]),
        receiver_shape(&classes.reference[name]),
    );
}

#[test]
fn the_script_starts_at_its_file_header_like_kotlinc() {
    assert_script_matches_kotlin(
        "packaged.kts",
        "// a package\n\npackage p\n\nimport kotlin.math.max\n\nval m = max(1, 2)\n",
    );
    assert_script_matches_kotlin(
        "annotated.kts",
        "// annotated\n@file:Suppress(\"UNUSED\")\n\nval a = 1\n",
    );
    assert_script_matches_kotlin("shebang.kts", "#!/usr/bin/env kotlin\n\nval a = 1\n");
    assert_script_matches_kotlin("commented.kts", "\n// leading\nval a = 1\n");
}

#[test]
fn a_script_class_name_comes_from_its_file_like_kotlinc() {
    assert_script_matches_kotlin("build.gradle.kts", "val name = \"build\"\n");
    assert_script_matches_kotlin("my-script.kts", "val name = \"dashed\"\n");
}

#[test]
fn script_template_selection_without_the_script_runtime_matches_kotlinc() {
    let classes = common::classes_against_kotlinc_module_without_script_runtime(&[(
        "bare.kts",
        "fun f() = 1\nprintln(f())\n",
    )]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

/// The standard definition's `args: Array<String>` names `kotlin.Array` and `kotlin.String` by
/// identity: a script that imports a same-named `String` or `Array` keeps the template's
/// constructor and reads `args` as kotlinc does.
#[test]
fn imports_do_not_rebind_the_template_parameter_type_like_kotlinc() {
    assert_module_matches_kotlinc(&[
        (
            "shadow/Shadow.kt",
            "package shadow\n\
             class String\n\
             class Array<T>\n",
        ),
        (
            "shadowed.kts",
            "import shadow.String\n\
             import shadow.Array\n\
             println(args.size)\n\
             val mine: Array<String> = Array()\n",
        ),
    ]);
}

/// A script template whose definition gives the script an implicit `Host` receiver and a default
/// import, as Gradle's do.
const HOST_TEMPLATE: &str = "package t\n\
\n\
import kotlin.script.experimental.annotations.KotlinScript\n\
import kotlin.script.experimental.api.*\n\
\n\
class Host {\n\
\x20   val name = \"host\"\n\
\x20   val tag = \"host tag\"\n\
\x20   fun greet(s: String) = \"hi $s from $name\"\n\
}\n\
\n\
@KotlinScript(fileExtension = \"host.kts\", compilationConfiguration = HostConfig::class)\n\
abstract class HostScript(val target: Host) {\n\
\x20   val tag = \"template tag\"\n\
}\n\
\n\
object HostConfig : ScriptCompilationConfiguration({\n\
\x20   implicitReceivers(Host::class)\n\
\x20   defaultImports(\"kotlin.math.abs\")\n\
\x20   isStandalone(false)\n\
})\n";

/// `HostConfig`, as the data krusty compiles against.
fn host_definition() -> krusty::script_definitions::ScriptDefinition {
    krusty::script_definitions::ScriptDefinition {
        template: Some("t.HostScript".to_string()),
        constructor_parameters: vec![krusty::script_definitions::ScriptParameter {
            name: "target".to_string(),
            classifier: "t.Host".to_string(),
            type_arguments: Vec::new(),
        }],
        implicit_receivers: vec!["t.Host".to_string()],
        default_imports: vec!["kotlin.math.abs".to_string()],
    }
}

fn assert_host_scripts_match_kotlinc(scripts: &[(&str, &str)]) {
    let classes = common::script_classes_against_kotlinc(
        &[("Host.kt", HOST_TEMPLATE)],
        "t.HostScript",
        scripts,
        &host_definition(),
    );
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

#[test]
fn an_implicit_receiver_is_a_constructor_value_its_members_reach_like_kotlinc() {
    assert_host_scripts_match_kotlinc(&[(
        "greet.host.kts",
        "val who = \"you\"\n\
         println(greet(who))\n\
         fun twice() = greet(name) + abs(-1)\n\
         println(twice())\n",
    )]);
}

#[test]
fn script_and_template_members_win_over_the_implicit_receiver_like_kotlinc() {
    assert_host_scripts_match_kotlinc(&[(
        "order.host.kts",
        "val name = \"script\"\n\
         println(tag)\n\
         println(greet(name))\n\
         listOf(1).forEach { greet(\"$it\") }\n\
         val reader = { greet(tag) }\n",
    )]);
}

/// A lambda in a statement captures the receiver's constructor parameter, whether it is inlined or
/// escapes; a lambda in a property initializer reads the field through the script instance.
#[test]
fn statement_lambdas_capture_the_implicit_receiver_parameter_like_kotlinc() {
    assert_host_scripts_match_kotlinc(&[(
        "lambdas.host.kts",
        "val f: () -> String = { greet(\"a\") }\n\
         println(listOf(1).map { greet(\"$it\") })\n\
         if (true) {\n\
         \x20   val g = { greet(name) }\n\
         \x20   println(g())\n\
         }\n\
         fun local() = greet(\"member\")\n",
    )]);
}
