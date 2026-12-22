//! `Classpath::metadata_call_facts` aligns a classpath function's bytecode candidate to its
//! `@Metadata` SOURCE signature, reporting how many leading descriptor params are REAL (an extension
//! receiver + the source value params). Any params beyond that are synthetic trailing params the
//! descriptor appends (a `@Composable` method's `(Composer, int)`), which the resolver truncates so a
//! source-arity call matches.
//!
//! These tests pin the REGRESSION guard: a normal/`vararg`/overloaded stdlib function must report its
//! FULL descriptor arity (no truncation), so the resolver never drops a real param — an earlier draft
//! truncated `mutableListOf<Int>()`'s `vararg` array down to zero (an empty-arg sibling overload's empty
//! value-param list prefix-matched), emitting an `invokestatic` with too few args → `VerifyError`.

use krusty::jvm::classpath::Classpath;
use krusty::types::{Ty, TypeName};

use super::common;

fn kept(cp: &Classpath, name: &str, params: &[Ty]) -> Option<usize> {
    // The return only tiebreaks return-distinguished overloads; `kept_params` here is decided by params.
    cp.metadata_call_facts(
        "kotlin/collections/CollectionsKt",
        name,
        params,
        &Ty::obj("java/lang/Object"),
        false,
        &|_| None,
    )
    .kept_params
}

#[test]
fn vararg_factory_keeps_its_array_param() {
    let jar = common::stdlib_jar();
    let cp = Classpath::new(vec![jar]);
    // `mutableListOf(vararg elements: T): MutableList<T>` → descriptor `([Ljava/lang/Object;)…`. The
    // `vararg` is ONE source value param (the array), so the kept count must be 1 — NOT 0 (which would
    // drop the array and underflow the operand stack at the call).
    let params = vec![Ty::array(Ty::obj("java/lang/Object"))];
    let mutable_kept = kept(&cp, "mutableListOf", &params);
    assert_eq!(
        mutable_kept,
        Some(1),
        "the vararg overload's array param must be kept (no truncation), got {mutable_kept:?}"
    );
    assert_eq!(
        kept(&cp, "listOf", &params),
        Some(1),
        "listOf's vararg array param must be kept too"
    );
}

#[test]
fn empty_factory_keeps_zero_params() {
    let jar = common::stdlib_jar();
    let cp = Classpath::new(vec![jar]);
    // The no-arg `listOf(): List<T>` overload — descriptor `()…`, zero params — aligns at zero kept,
    // which equals its descriptor arity, so the resolver truncates nothing.
    assert_eq!(kept(&cp, "listOf", &[]), Some(0));
}

#[test]
fn suspend_fact_is_descriptor_aligned_across_mangled_and_same_named_overloads() {
    // Keep every declaration synthetic while retaining the collision that a name-wide suspend set
    // cannot represent: one source name denotes an ordinary method whose real parameter happens to
    // be `Continuation`, plus a value-class-mangled suspend overload and its `$default` synthetic.
    let Some(library) = common::compile_libs(
        "SuspendFactLibrary",
        &[(
            "SuspendOverloads.kt",
            "package fixtures\n\
import kotlin.coroutines.Continuation\n\
fun pick(c: Continuation<Unit>): String = \"plain\"\n\
suspend fun pick(value: UInt, suffix: String = \"!\"): String = \"$value$suffix\"\n",
        )],
    ) else {
        return;
    };
    let cp = Classpath::new(vec![library]);
    let owner = "fixtures/SuspendOverloadsKt";
    let class = cp.find(owner).expect("synthetic facade");
    let plain = class
        .methods
        .iter()
        .find(|method| method.name == "pick")
        .expect("ordinary overload");
    let mangled = class
        .methods
        .iter()
        .find(|method| method.name.starts_with("pick-") && !method.name.ends_with("$default"))
        .expect("mangled suspend overload");
    let default = class
        .methods
        .iter()
        .find(|method| method.name.ends_with("$default"))
        .expect("mangled suspend default synthetic");
    let continuation = Ty::obj("kotlin/coroutines/Continuation");
    let underlying = |name: TypeName| name.matches("kotlin/UInt").then_some(Ty::Int);

    let plain_facts = cp.metadata_call_facts(
        owner,
        &plain.name,
        &[continuation],
        &Ty::String,
        false,
        &underlying,
    );
    assert_eq!(plain_facts.kept_params, Some(1));
    assert!(
        !plain_facts.suspend,
        "the mangled suspend sibling must not strip an ordinary Continuation parameter"
    );

    let suspend_facts = cp.metadata_call_facts(
        owner,
        &mangled.name,
        &[Ty::Int, Ty::String, continuation],
        &Ty::obj("java/lang/Object"),
        false,
        &underlying,
    );
    assert_eq!(suspend_facts.kept_params, Some(2));
    assert!(
        suspend_facts.suspend,
        "mangled JVM name must retain suspend"
    );

    // `$default` has no metadata entry. Its caller strips the suffix and the non-identifying
    // mask/marker ABI tail before this generic alignment; the remaining source-plus-Continuation
    // shape must select the same declaration, report two source parameters, and retain `suspend`.
    let default_facts = cp.metadata_call_facts(
        owner,
        default
            .name
            .strip_suffix("$default")
            .expect("selected default synthetic"),
        &[Ty::Int, Ty::String, continuation],
        &Ty::obj("java/lang/Object"),
        false,
        &underlying,
    );
    assert_eq!(default_facts.kept_params, Some(2));
    assert!(default_facts.suspend);
}

#[test]
fn top_level_jvm_overloads_wrappers_are_ignored_in_favor_of_metadata_declarations() {
    use krusty::jvm::jvm_libraries::JvmLibraries;
    use krusty::libraries::{Callables, FnKind};
    use krusty::symbol_source::{SymbolNamespace, SymbolSource};
    use krusty::types::type_name;

    let Some(library) = common::compile_libs(
        "JvmOverloadsMetadataLibrary",
        &[(
            "Overloads.kt",
            "package dep\n\
import kotlin.jvm.JvmOverloads\n\
@JvmOverloads fun makeElement(\n\
    debugName: String,\n\
    tag: String? = null,\n\
    extra: Any? = null,\n\
    flag: Boolean = false,\n\
): String = \"$debugName:$tag:$extra:$flag\"\n\
fun sibling(a: String): String = \"one:$a\"\n\
@JvmOverloads fun sibling(a: String, b: Int, c: Int = 7): String = \"three:$a:$b:$c\"\n\
@JvmOverloads fun String.decorate(prefix: String = \"[\", suffix: String = \"]\"): String = \"$prefix$this$suffix\"\n",
        )],
    ) else {
        return;
    };
    let cp = Classpath::new(vec![library.clone(), common::stdlib_jar()]);
    let facade = "dep/OverloadsKt";
    let str_ty = Ty::String;
    let obj_ty = Ty::obj("java/lang/Object");

    // Java-only `@JvmOverloads` wrapper has no `@Metadata` entry and must not pretend to match.
    let short_wrapper =
        cp.metadata_call_facts(facade, "makeElement", &[str_ty], &str_ty, false, &|_| None);
    assert_eq!(short_wrapper.source_name, None);
    assert_eq!(short_wrapper.kept_params, None);

    // `@JvmOverloads` wrapper `sibling(String, Int)` must not falsely align to `sibling(String)`.
    let sibling_wrapper = cp.metadata_call_facts(
        facade,
        "sibling",
        &[str_ty, Ty::Int],
        &str_ty,
        false,
        &|_| None,
    );
    assert_eq!(sibling_wrapper.source_name, None);
    assert_eq!(sibling_wrapper.kept_params, None);

    // Full declaration and `$default` bridge both align to the 4-parameter metadata declaration.
    let full = cp.metadata_call_facts(
        facade,
        "makeElement",
        &[str_ty, str_ty, obj_ty, Ty::Boolean],
        &str_ty,
        false,
        &|_| None,
    );
    assert_eq!(full.source_name.as_deref(), Some("makeElement"));
    assert_eq!(full.kept_params, Some(4));
    assert!(full.declared_params.is_some());

    let default_bridge = cp.metadata_default_call_facts_name(
        type_name(facade),
        "makeElement",
        &[str_ty, str_ty, obj_ty, Ty::Boolean, Ty::Int, obj_ty],
        &str_ty,
        &|_| None,
    );
    assert_eq!(default_bridge.source_name.as_deref(), Some("makeElement"));
    assert_eq!(default_bridge.kept_params, Some(4));
    assert!(default_bridge.declared_params.is_some());

    // `JvmLibraries` exposes only the `@Metadata` declarations for top-level lookups (no
    // `@JvmOverloads` wrappers and no extension functions leaked as top-level candidates).
    let libs = JvmLibraries::new(std::sync::Arc::new(cp)).expect("JVM provider");
    let pkg = SymbolNamespace::Package(type_name("dep"));
    let top_level_params = |name: &str| -> Vec<usize> {
        let symbols = libs.symbols(pkg, name);
        let functions = match &symbols.callables {
            Callables::Functions(_) | Callables::Both { .. } => symbols.callables.functions(),
            _ => &[][..],
        };
        let mut arities: Vec<usize> = functions
            .iter()
            .filter(|f| f.kind == FnKind::TopLevel)
            .map(|f| f.callable.params.len())
            .collect();
        arities.sort_unstable();
        arities
    };
    assert_eq!(top_level_params("makeElement"), vec![4]);
    assert_eq!(top_level_params("sibling"), vec![1, 3]);
    assert_eq!(top_level_params("decorate"), Vec::<usize>::new());
}
