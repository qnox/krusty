//! What a supertype list may name: kotlinc's checks for a class called or listed where only an
//! interface can stand, a second class, and a type parameter.

use super::common;
use krusty::kotlin_version::KotlinVersion;

const SOURCE: &str = "\
open class A
open class B
open class Open(x: Int)
interface M

interface CallsAny : Any()
interface CallsClass : Open(1)
interface CallsInterface : M()
interface ListsTwo : A, B
interface CallsTwo : A(), B()

class Bare : A, B
class CallsFirst : A(), B
class CallsSecond : A, B()
class CallsBoth : A(), B()
object Single : A(), B()
class CallsClassAndInterface : A(), M()
class CallsInterfaceFirst : M(), A()

class OfParameter<T> : T
class CallsParameter<T> : T()
interface Widens<T> : T
class Outer<T> {
    inner class In : T
}

fun anonymous() {
    val both = object : A(), B() {}
}

fun <U> generic() {
    val of = object : U {}
}
";

/// An extension or contextual function type is no supertype without its language feature.
const EXTENSION_FUNCTIONS: &str = "\
class A
class Extending : Int.() -> Unit { override fun invoke(p1: Int) {} }
class Contextual : context(A) () -> Unit { override fun invoke(p1: A) {} }
interface ExtendingInterface : A.(Int) -> Int
abstract class Generic<T> : T.() -> T
";

/// A function type called as a superclass through a typealias, and the result of an anonymous
/// object whose only supertype is erroneous.
const CALLED_AND_ERRONEOUS: &str = "\
typealias Fn = () -> Unit
typealias Later = suspend () -> Unit
typealias Same<T> = (T) -> T

class Called : Fn()
class CalledSuspend : Later()
class CalledGeneric : Same<Int>()
interface CalledByInterface : Fn()

fun <T> calledParameter() = object : T() {}
fun <T> listedParameter() = object : T {}
class Owner<T> {
    fun f() = object : T() {}
}
fun unresolved() = object : Unres() {}
";

fn check_like_kotlinc(source: &str, release: KotlinVersion) {
    let work = common::scratch_dir().expect("allocate a scratch directory");
    let text = |name: &str| work.join(name).to_string_lossy().into_owned();
    std::fs::write(work.join("Source.kt"), source).expect("write the source");
    let command_line = |output: &str| vec![text("Source.kt"), "-d".into(), text(output)];
    let (kotlinc_code, kotlinc_stderr) = common::kotlinc_server::kotlinc_compile_for_release(
        &release.to_string(),
        &command_line("kotlinc"),
    )
    .expect("the reference kotlinc is available");
    let krusty = std::process::Command::new(common::krusty_binary())
        .arg(format!("-Xkotlin-reference-version={release}"))
        .args(command_line("krusty"))
        .output()
        .expect("run krusty");
    common::assert_same_cli_diagnostic_stream(&krusty, kotlinc_code, &kotlinc_stderr, &work, &[]);
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_2_4_supertype_list_is_checked_like_kotlinc() {
    check_like_kotlinc(SOURCE, KotlinVersion::V2_4_21);
}

#[test]
fn a_2_5_supertype_list_is_checked_like_kotlinc() {
    check_like_kotlinc(SOURCE, KotlinVersion::V2_5_0);
}

#[test]
fn a_2_4_extension_function_supertype_is_rejected_like_kotlinc() {
    check_like_kotlinc(EXTENSION_FUNCTIONS, KotlinVersion::V2_4_21);
}

#[test]
fn a_2_5_extension_function_supertype_is_rejected_like_kotlinc() {
    check_like_kotlinc(EXTENSION_FUNCTIONS, KotlinVersion::V2_5_0);
}

#[test]
fn a_2_4_called_function_alias_and_erroneous_supertype_are_checked_like_kotlinc() {
    check_like_kotlinc(CALLED_AND_ERRONEOUS, KotlinVersion::V2_4_21);
}

#[test]
fn a_2_5_called_function_alias_and_erroneous_supertype_are_checked_like_kotlinc() {
    check_like_kotlinc(CALLED_AND_ERRONEOUS, KotlinVersion::V2_5_0);
}
