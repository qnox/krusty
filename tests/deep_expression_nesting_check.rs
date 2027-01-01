//! The recursive passes over source nesting — the checker, the checked-FIR lowering expression
//! funnel, and the parser's expression/type/statement/declaration funnels — are depth-bounded
//! (`expr_depth`, 500 semantic levels; 1000 parser entries) and promise the bound is survivable:
//! past it the construct degrades (`Error` type / lowering bail / parser error node with a
//! balanced skip), the file is skipped, never crashed. That promise must hold on a
//! 2 MiB thread stack even in unoptimized builds. Before the large match arms were extracted, a
//! single `expr_inner` frame was ~120–150 KiB; after extraction, the smaller recursive frames still
//! exhaust 2 MiB before reaching the documented bound. Each pass now grows temporary stack segments
//! on the same thread as needed. Every regression below executes the compiler in an EXPLICIT 2 MiB
//! child thread: the canonical suite raises `RUST_MIN_STACK` to 128 MiB for unrelated legacy tests,
//! so merely relying on libtest's ambient thread would make these tests green without exercising
//! stack growth. This is a front-end + lowering regression guard — no classpath needed, so it runs
//! everywhere.

use krusty::diag::DiagSink;
use krusty::frontend::analyze_source_standalone;
use krusty::jvm::classpath::Classpath;
use krusty::lexer::lex;
use krusty::parser::parse;
use krusty::source::SourceInput;

/// Returns (diagnostics, emitted-through-the-whole-pipeline). Lowering may legitimately bail
/// (`None`) past the depth guard — the promise under test is "degrade, never crash".
fn compile(src: &str) -> (Vec<String>, bool) {
    let mut d = DiagSink::new();
    let inputs = [SourceInput::kotlin(src).with_file_stem("Deep")];
    let stems = ["Deep".to_string()];
    let cp = std::sync::Arc::new(Classpath::new(Vec::new()));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(cp.clone())
            .expect("JVM provider initialization"),
    );
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        krusty::frontend::PlatformProvider::jvm(platform),
        &krusty::features::Session::from(
            krusty::features::LangFeatures::from_source_in_environment(src),
        ),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut d,
    );
    let outputs =
        krusty::compiler::emit_analyzed(analysis, &stems, &krusty_jvm::JvmBackend::new(cp), &mut d);
    let emitted = !outputs.is_empty();
    (d.diags.iter().map(|x| x.msg.clone()).collect(), emitted)
}

const REGRESSION_STACK_BYTES: usize = 2 * 1024 * 1024;

/// Run one complete compiler scenario on the small stack whose survival contract this module
/// verifies. An explicit `Builder::stack_size` is essential: `run-tests.sh` deliberately exports a
/// much larger `RUST_MIN_STACK`, and CI would otherwise test only the depth diagnostics while
/// silently ceasing to test same-thread stack growth. Keep the closure on one OS thread so this
/// also exercises `stacker`'s required thread-affinity behavior.
fn on_regression_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let handle = std::thread::Builder::new()
        .name("deep-expression-2mib".to_string())
        .stack_size(REGRESSION_STACK_BYTES)
        .spawn(f)
        .expect("spawn the explicit 2 MiB expression-regression thread");
    match handle.join() {
        Ok(value) => value,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

fn compile_on_regression_stack(src: String) -> (Vec<String>, bool) {
    on_regression_stack(move || compile(&src))
}

#[test]
fn deep_left_leaning_boolean_chain_compiles_on_two_mib_stack() {
    // 400 operands → recursion depth ~400, inside the 500 depth guard: must compile cleanly
    // through the whole pipeline without exhausting the calling thread's stack.
    let chain = vec!["true"; 400].join(" && ");
    let src = format!("fun deep(): Boolean = {chain}\n");
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "400-deep chain is inside the depth guard and must emit"
    );
}

#[test]
fn deep_constant_arithmetic_chain_folds_on_two_mib_stack() {
    // Every operand is a constant, so lowering folds the whole 400-deep chain: the constant
    // evaluation recurses to the bottom before the lowering dispatcher descends at all.
    let chain = vec!["1"; 400].join(" + ");
    let src = format!("fun deep(): Int = {chain}\n");
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "400-deep constant chain is inside the depth guard and must emit"
    );
}

#[test]
fn deep_const_string_initializer_folds_on_two_mib_stack() {
    // A `const val` initializer is evaluated by the resolver's constant evaluator, which recurses
    // once per operand of a left-nested chain and has no depth cap of its own. At 480 operands,
    // inside the 500-level semantic bound, it must fold on the explicit 2 MiB stack.
    let chain = vec!["\"ab\""; 480].join(" + ");
    let src = format!("object Tables {{\n    const val PACKED = {chain}\n}}\n");
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "480-operand const string chain is inside the depth guard and must emit"
    );
}

#[test]
fn deep_string_concatenation_flattens_on_two_mib_stack() {
    // A left-nested `s + "a" + s + ...` chain is one concatenation as deep as it is long; its
    // parts are collected without recursing once per level.
    let chain = vec!["s + \"a\""; 200].join(" + ");
    let src = format!("fun deep(s: String): String = {chain}\n");
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "400-part concatenation is inside the depth guard and must emit"
    );
}

#[test]
fn deep_inferred_return_chain_preinfers_on_two_mib_stack() {
    // No declared return type → the MODULE-LEVEL pre-inference pass checks the expression body
    // before any per-file check runs, so it recurses just as deep and must survive on the explicit
    // 2 MiB regression stack too (it used to run the checker recursion unwrapped on that thread).
    let chain = vec!["true"; 400].join(" && ");
    let src = format!("fun deep() = {chain}\n");
    let es = on_regression_stack(move || {
        let mut d = DiagSink::new();
        let _ = analyze_source_standalone(&src, &mut d);
        d.diags.iter().map(|x| x.msg.clone()).collect::<Vec<_>>()
    });
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
}

#[test]
fn deep_paren_nesting_parses_on_two_mib_stack() {
    // 400 nested parens → PARSER recursion depth ~400 entries, inside the parser's 1000-entry
    // depth guard: must parse and compile cleanly. Parens are grouping-only (no AST node), so the
    // downstream passes see a depth-1 expression — the parser's own recursion is the pass under
    // test here. A left-leaning `&&` chain parses iteratively, so the chain tests above never
    // exercise it.
    let src = format!(
        "fun deep(): Int = {}1{}\n",
        "(".repeat(400),
        ")".repeat(400)
    );
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "400 nested parens are inside the parser depth guard and must emit"
    );
}

#[test]
fn beyond_depth_guard_paren_nesting_degrades_on_two_mib_stack() {
    // 1500 nested parens → past the parser's 1000-entry depth guard: the parser must emit a
    // diagnostic and produce an error expression — degrade, never crash — on the explicit 2 MiB
    // regression stack in an unoptimized build.
    let src = format!(
        "fun deep(): Int = {}1{}\n",
        "(".repeat(1500),
        ")".repeat(1500)
    );
    let (es, _) = compile_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|m| m.contains("expression nesting too deep"))
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "the guard must diagnose one failed expression, not once per unwinding parser frame; got: {es:?}"
    );
    assert!(
        !es.iter().any(|m| m.contains("Expecting ')'")),
        "balanced recovery must consume the rejected interior while leaving one closer for each enclosing frame; got: {es:?}"
    );
}

#[test]
fn deep_nested_call_chain_inside_guard_compiles_on_two_mib_stack() {
    // 450-deep genuine call nesting `f(f(f(…f(1)…)))` — inside every 500 depth guard. Unlike
    // parens (grouping-only, no AST node), each level IS an AST node, so the checker and lowering
    // recurse the full 450 levels over call handling — much larger unoptimized frames than the
    // `&&`-chain levels above. Must compile on the explicit 2 MiB regression stack.
    let src = format!(
        "fun f(x: Int): Int = x\nfun deep(): Int = {}1{}\n",
        "f(".repeat(450),
        ")".repeat(450)
    );
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "450-deep call chain is inside every depth guard and must emit"
    );
}

#[test]
fn deep_label_chain_parses_on_two_mib_stack() {
    // 100k stacked expression labels (`l@ l@ … 1`) — the label prefix is consumed iteratively,
    // so chain length must cost O(1) stack. Per-label recursion in `parse_prefix` was an
    // unguarded, un-grown path: deep enough chains overflowed even the grown segment.
    let src = format!("fun deep(): Int = {}1\n", "l@ ".repeat(100_000));
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(emitted, "label chain is a semantic no-op and must emit");
}

#[test]
fn beyond_depth_guard_chain_degrades_on_two_mib_stack() {
    // 700 operands → past the 500 depth guard: the expression may type as `Error` (diagnostics are
    // allowed), but the compiler must return, not crash.
    let chain = vec!["true"; 700].join(" && ");
    let src = format!("fun deep(): Boolean = {chain}\n");
    let _ = compile_on_regression_stack(src);
}

/// Lex + parse only, on the regression stack — for shapes whose parser recursion is the pass under
/// test but whose parsed form (deep generic types, deep nested classes) the later passes do not yet
/// admit. Returns the parse diagnostics.
fn parse_only_on_regression_stack(src: String) -> Vec<String> {
    on_regression_stack(move || {
        let mut d = DiagSink::new();
        let toks = lex(&src, &mut d);
        let _ = parse(&src, &toks, &mut d);
        d.diags.iter().map(|x| x.msg.clone()).collect()
    })
}

#[test]
fn deep_paren_type_nesting_compiles_on_two_mib_stack() {
    // 400 nested type parens in DECLARATION position (`fun deep(): ((((Int)))) = 1`) — `parse_type`
    // recursion, not `parse_bp`, so the expression guard never sees it. Parens are grouping-only in
    // type position too (the TypeRef collapses to `Int`), so the parser's own recursion is the pass
    // under test; the rest of the pipeline sees a flat type and must emit.
    let src = format!(
        "fun deep(): {}Int{} = 1\n",
        "(".repeat(400),
        ")".repeat(400)
    );
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "400 nested type parens are inside the type depth guard and must emit"
    );
}

#[test]
fn beyond_depth_guard_paren_type_nesting_degrades_on_two_mib_stack() {
    // 5000 nested type parens → far past the parser's type depth guard AND past what one grown
    // stack segment can absorb: the parser must emit ONE diagnostic and degrade to an error type —
    // never crash — on the explicit 2 MiB regression stack in an unoptimized build.
    let src = format!(
        "fun deep(): {}Int{} = 1\n",
        "(".repeat(5000),
        ")".repeat(5000)
    );
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|m| m.contains("type nesting too deep"))
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "the guard must diagnose one failed type, not once per unwinding parser frame; got: {es:?}"
    );
    assert!(
        !es.iter().any(|m| m.contains("Expecting ')'")),
        "balanced recovery must consume the rejected interior while leaving one closer for each enclosing frame; got: {es:?}"
    );
}

#[test]
fn beyond_depth_guard_annotation_value_nesting_degrades_on_two_mib_stack() {
    // Annotation arrays and nested annotations recurse through `parse_annotation_value` while a
    // declaration prefix is still being consumed. They do not pass through `parse_bp`, so they
    // must explicitly join the expression-depth lane; otherwise this shape overflows before the
    // guarded class parser is even entered.
    let src = format!(
        "@Synthetic({}0{})\nclass SyntheticTarget\n",
        "[".repeat(5000),
        "]".repeat(5000)
    );
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|message| message.contains("expression nesting too deep"))
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "annotation-value recursion must share the expression guard and diagnose once; got: {es:?}"
    );
    assert!(
        !es.iter().any(|message| message.contains("Expecting ']'")),
        "balanced recovery must leave one ']' for every enclosing annotation array; got: {es:?}"
    );
}

#[test]
fn deep_generic_type_nesting_parses_on_two_mib_stack() {
    // 400 nested generic arguments (`List<List<…<Int>…>>`) — `parse_type` → `parse_type_args` →
    // `parse_type` recursion in declaration position. Parse-only: the later passes recurse over the
    // genuinely deep TypeRef tree separately; the parser's stack survival is the contract here.
    let src = format!(
        "fun deep(): {}Int{} = TODO()\n",
        "List<".repeat(400),
        ">".repeat(400)
    );
    let es = parse_only_on_regression_stack(src);
    assert!(es.is_empty(), "expected no parse diagnostics, got: {es:?}");
}

#[test]
fn beyond_depth_guard_generic_type_nesting_degrades_on_two_mib_stack() {
    // 5000 nested generic arguments → past the type depth guard: one diagnostic, then a recovery
    // that treats `<`/`>` as brackets (in type position they always are) so each enclosing
    // `parse_type_args` frame finds exactly the one `>` it expects — no `expected '>'` cascade.
    let src = format!(
        "fun deep(): {}Int{} = TODO()\n",
        "List<".repeat(5000),
        ">".repeat(5000)
    );
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|m| m.contains("type nesting too deep"))
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "the guard must diagnose one failed type, not once per unwinding parser frame; got: {es:?}"
    );
    assert!(
        !es.iter().any(|m| m.contains("Expecting '>'")),
        "angle-aware recovery must leave one '>' for each enclosing type-argument frame; got: {es:?}"
    );
}

#[test]
fn beyond_depth_guard_type_arguments_of_a_call_degrade_on_two_mib_stack() {
    // The call-site lookahead that decides whether `<…>` is a type-argument list walks the same
    // nesting before `parse_type` and its guard run; it must stop descending instead of
    // overflowing, and leave the one depth diagnostic to the type parser.
    let src = format!(
        "fun g() = f<{}Int{}>()\n",
        "List<".repeat(5000),
        ">".repeat(5000)
    );
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|m| m.contains("type nesting too deep"))
        .count();
    assert_eq!(depth_diagnostics, 1, "got: {es:?}");
}

#[test]
fn deep_block_nesting_compiles_on_two_mib_stack() {
    // 400 nested `while (true) { … }` statement blocks — `parse_stmt` → `parse_block_expr` →
    // `parse_stmt` recursion, which never passes through `parse_bp`. 400 is inside the checker's
    // and lowering's 500-level block guards too, so the whole pipeline must compile and emit on
    // the explicit 2 MiB regression stack.
    let src = format!(
        "fun deep() {{ {}val x = 0 {}}}\n",
        "while (true) { ".repeat(400),
        "} ".repeat(400)
    );
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(es.is_empty(), "expected no diagnostics, got: {es:?}");
    assert!(
        emitted,
        "400 nested statement blocks are inside every depth guard and must emit"
    );
}

#[test]
fn beyond_depth_guard_block_nesting_degrades_on_two_mib_stack() {
    // 5000 nested `while` blocks → far past the statement depth guard and past one grown stack
    // segment: one diagnostic, balanced recovery leaving one `}` per enclosing block frame.
    let src = format!(
        "fun deep() {{ {}val x = 0 {}}}\n",
        "while (true) { ".repeat(5000),
        "} ".repeat(5000)
    );
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|m| m.contains("statement nesting too deep"))
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "the guard must diagnose one failed statement, not once per unwinding parser frame; got: {es:?}"
    );
    assert!(
        !es.iter().any(|m| m.contains("Expecting '}'")),
        "balanced recovery must leave one '}}' for each enclosing block frame; got: {es:?}"
    );
}

#[test]
fn beyond_depth_guard_block_nesting_never_emits_on_two_mib_stack() {
    // The same 5000-deep shape through the FULL pipeline entry: the trip diagnostic must gate
    // emission (`has_errors` short-circuits lowering/emit), pinning the property that makes the
    // parser's degraded error nodes safe downstream — nothing past the front end ever sees them.
    let src = format!(
        "fun deep() {{ {}val x = 0 {}}}\n",
        "while (true) { ".repeat(5000),
        "} ".repeat(5000)
    );
    let (es, emitted) = compile_on_regression_stack(src);
    assert!(
        es.iter().any(|m| m.contains("statement nesting too deep")),
        "the trip diagnostic must surface through the pipeline entry; got: {es:?}"
    );
    assert!(!emitted, "a tripped file must never emit");
}

#[test]
fn deep_nested_class_nesting_parses_on_two_mib_stack() {
    // 300 nested class declarations — `parse_class` → member loop → `parse_class` recursion.
    // Parse-only: nested classes hoist to flat top-level decls (`C.C.C…`), and the parser's stack
    // survival plus clean hoisting is the contract under test.
    let src = format!("{}{}", "class C { ".repeat(300), "} ".repeat(300));
    let es = parse_only_on_regression_stack(src);
    assert!(es.is_empty(), "expected no parse diagnostics, got: {es:?}");
}

#[test]
fn beyond_depth_guard_class_nesting_degrades_on_two_mib_stack() {
    // 5000 nested class declarations → past the declaration depth guard: one diagnostic, balanced
    // recovery leaving one `}` per enclosing class-body frame — degrade, never crash.
    let src = format!("{}{}", "class C { ".repeat(5000), "} ".repeat(5000));
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|m| m.contains("declaration nesting too deep"))
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "the guard must diagnose one failed declaration, not once per unwinding parser frame; got: {es:?}"
    );
    assert!(
        !es.iter().any(|m| m.contains("Expecting '}'")),
        "balanced recovery must leave one '}}' for each enclosing class-body frame; got: {es:?}"
    );
}

#[test]
fn mixed_statement_and_declaration_nesting_shares_one_guard_on_two_mib_stack() {
    // Alternate all the structural origins that share `stmt_depth`: a local class declaration, its
    // initializer block, and a nested while statement. Separate per-origin budgets would allow the
    // combined recursion to run several times deeper than the documented limit. The unified guard
    // must trip exactly once and recover through every enclosing class/block closer.
    let src = format!(
        "fun deep() {{ {}val x = 0 {} }}\n",
        "class SyntheticNode { init { while (true) { ".repeat(2000),
        "} } } ".repeat(2000)
    );
    let es = parse_only_on_regression_stack(src);
    let depth_diagnostics = es
        .iter()
        .filter(|message| {
            message.contains("statement nesting too deep")
                || message.contains("declaration nesting too deep")
        })
        .count();
    assert_eq!(
        depth_diagnostics, 1,
        "mixed structural recursion must consume one shared budget and diagnose once; got: {es:?}"
    );
    assert!(
        !es.iter().any(|message| message.contains("Expecting '}'")),
        "shared recovery must preserve every enclosing class/block closer; got: {es:?}"
    );
}
