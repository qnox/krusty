//! LocalVariableTable parity with kotlinc 2.4.0.

use super::common;

fn run(name: &str, src: &str, class: &str) {
    match common::byte_diff_against_kotlinc(name, src, class) {
        None => eprintln!("skip ({name}: reference toolchain unavailable)"),
        Some(Ok(())) => {}
        Some(Err(e)) => panic!("{e}"),
    }
}

fn javap_krusty(name: &str, src: &str, class: &str) -> Option<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    let classes = common::compile_in_process(src, name, &[stdlib], Some(jdk.as_path()))
        .unwrap_or_else(|| panic!("{name}: krusty failed to compile"));
    let (_, bytes) = classes
        .iter()
        .find(|(emitted, _)| emitted == class)
        .unwrap_or_else(|| panic!("{class} was not emitted"));
    let dir = common::scratch_dir().expect("scratch dir");
    let class_file = dir.join(format!("{class}.class"));
    std::fs::write(&class_file, bytes).unwrap();
    Some(
        common::javap(&["-c", "-l", "-p", &class_file.to_string_lossy()])
            .expect("pooled JavaRunner unavailable"),
    )
}

fn assert_lvt_entry(text: &str, name: &str, descriptor: &str) {
    let found = text.lines().any(|line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        fields.len() == 5
            && fields[0].parse::<u32>().is_ok()
            && fields[1].parse::<u32>().is_ok()
            && fields[2].parse::<u16>().is_ok()
            && fields[3] == name
            && fields[4] == descriptor
    });
    assert!(found, "LVT entry for {name}: {descriptor} missing:\n{text}");
}

#[test]
fn params_only() {
    run(
        "lvtParams",
        "fun onlyParams(x: Long, y: Double): Long {\n    return x\n}\n",
        "LvtParamsKt",
    );
}

#[test]
fn instance_receiver_and_parameters_are_recorded() {
    let src = "class Worker {\n\
    fun work(input: Long): Long {\n\
        val result = input + 1\n\
        return result\n\
    }\n\
}\n";
    let Some(text) = javap_krusty("lvtInstance", src, "Worker") else {
        eprintln!("skip (lvtInstance: JAVA_HOME unavailable)");
        return;
    };
    for (name, descriptor) in [("result", "J"), ("this", "LWorker;"), ("input", "J")] {
        assert_lvt_entry(&text, name, descriptor);
    }
}

#[test]
fn locals_in_declaration_order() {
    run(
        "lvtLocals",
        "fun locals(p: Int): Int {\n    val a = p + 1\n    val b = a + 2\n    return a + b\n}\n",
        "LvtLocalsKt",
    );
}

#[test]
fn nested_scope_local_closes_first() {
    let src = "fun mixed(p: Int, q: String): Int {\n\
    val a = p + 1\n\
    var b = a + 2\n\
    if (b > 3) {\n\
        val inner = b + p\n\
        b = inner\n\
    }\n\
    val c = b\n\
    return c\n\
}\n";
    let Some(text) = javap_krusty("lvtNested", src, "LvtNestedKt") else {
        eprintln!("skip (lvtNested: JAVA_HOME unavailable)");
        return;
    };
    let entry = |name: &str| -> (u32, u32) {
        let line = text
            .lines()
            .find(|l| l.split_whitespace().nth(3) == Some(name))
            .unwrap_or_else(|| panic!("LVT entry for {name} missing:\n{text}"));
        let it = l_nums(line);
        (it.0, it.1)
    };
    fn l_nums(l: &str) -> (u32, u32) {
        let mut ws = l.split_whitespace();
        let start = ws.next().unwrap().parse().unwrap();
        let len = ws.next().unwrap().parse().unwrap();
        (start, len)
    }
    let (inner_start, inner_len) = entry("inner");
    let (a_start, a_len) = entry("a");
    assert!(
        inner_len < a_len,
        "scoped 'inner' (start {inner_start}, len {inner_len}) must be shorter than method-scope 'a' (start {a_start}, len {a_len})\n{text}"
    );
    assert!(inner_start > a_start, "'inner' opens after 'a'\n{text}");
}

#[test]
fn guarded_param_fn_full_bytes() {
    run(
        "lvtGuarded",
        "fun act() {\n}\n\
fun len2(s: String): Int {\n    act()\n    return 5\n}\n",
        "LvtGuardedKt",
    );
}

#[test]
fn source_local_forms_are_recorded() {
    let src = r#"
fun loop(xs: IntArray): Int {
    var sum = 0
    for (item in xs) {
        sum += item
    }
    return sum
}

fun rangeLoop(): Int {
    var total = 0
    for (index in 0..2) {
        total += index
    }
    return total
}

fun unitLoop(values: List<Unit>): Int {
    var total = 0
    for (value in values) {
        total++
    }
    return total
}

data class Pairish(val first: Int, val second: String)

fun destructure(pair: Pairish): Int {
    val (number, text) = pair
    return number + text.length
}

fun late(): String {
    lateinit var text: String
    text = "OK"
    return text
}

fun captured(): Int {
    var value = 1
    val read = { value }
    value = 2
    return read()
}

class Delegate {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 1
}

fun delegated(): Int {
    val value: Int by Delegate()
    return value
}
"#;
    let Some(text) = javap_krusty("lvtSourceForms", src, "LvtSourceFormsKt") else {
        eprintln!("skip (lvtSourceForms: JAVA_HOME unavailable)");
        return;
    };

    for (name, descriptor) in [
        ("sum", "I"),
        ("item", "I"),
        ("index", "I"),
        ("value", "Lkotlin/Unit;"),
        ("number", "I"),
        ("text", "Ljava/lang/String;"),
        ("value", "Lkotlin/jvm/internal/Ref$IntRef;"),
        ("read", "Lkotlin/jvm/functions/Function0;"),
        ("value$delegate", "LDelegate;"),
    ] {
        assert_lvt_entry(&text, name, descriptor);
    }
}

#[test]
fn catch_parameter_is_recorded() {
    let src = "fun caught(): Int {\n\
    try {\n\
        return 1\n\
    } catch (failure: Exception) {\n\
        return 2\n\
    }\n\
}\n";
    let Some(text) = javap_krusty("lvtCatch", src, "LvtCatchKt") else {
        eprintln!("skip (lvtCatch: JAVA_HOME unavailable)");
        return;
    };
    assert_lvt_entry(&text, "failure", "Ljava/lang/Exception;");
}

fn assert_identical_with_stdlib(name: &str, src: &str) {
    let class = format!("{name}Kt");
    common::byte_diff_against_kotlinc_cp(name, src, &class, &[common::stdlib_jar()])
        .expect("the reference kotlinc is provisioned")
        .unwrap_or_else(|diff| panic!("{class} differs from kotlinc:\n{diff}"));
}

/// `endUnreferencedDoWhileLocals`: a local a written `do … while` body declares may be undeclared
/// when `continue` reaches the condition, so unless the condition reads it its range ends where
/// the condition starts. A local the condition reads stays live through it.
#[test]
fn a_do_while_body_local_the_condition_does_not_read_ends_at_the_condition() {
    assert_identical_with_stdlib(
        "LvtDoWhileLocals",
        "fun sum(n: Int): Int { var s = 0; var k = 0; do { val w = k * 2; s += w; k++ } while (k < n); return s }\n\
         fun read(n: Int): Int { var s = 0; do { val w = s + 1; s = w } while (w < n); return s }\n",
    );
}

/// A counted loop that steps before its body keeps the `for` loop's origin, so kotlinc emits its
/// loop variable ahead of the loop labels and every body local lives through the condition. The
/// overflow-guarded shape is a counter `do … while` of its own and ends them early.
#[test]
fn a_counted_loop_keeps_its_variable_through_its_condition() {
    assert_identical_with_stdlib(
        "LvtCountedLoops",
        "fun constant(): Int { var s = 0; for (i in 1..4) s += i; return s }\n\
         fun stepped(): Int { var s = 0; for (i in 1..9 step 2) s += i; return s }\n\
         fun reversed(): Int { var s = 0; for (i in (1..4).reversed()) s += i; return s }\n\
         fun bounded(n: Int): Int { var s = 0; for (i in 1..n) s += i; return s }\n",
    );
}

#[test]
fn dependency_inline_lambda_lists_destructured_parameters_after_its_marker() {
    common::assert_classes_identical_to_kotlinc(
        "DestructuredMapLambda",
        r#"
fun read(input: Map<String, String?>): List<String> =
    input.mapNotNull { (name, value) ->
        val text = value ?: return@mapNotNull null
        "$name=$text"
    }
fun ignored(input: List<Pair<String, String>>): List<String> =
    input.map { (_, _) ->
        val text = "okay"
        "a$text"
    }
"#,
        &["DestructuredMapLambdaKt"],
    );
}

#[test]
fn source_inline_lambda_lists_destructured_parameters_after_its_marker() {
    common::assert_classes_identical_to_kotlinc(
        "DestructuredSourceLambda",
        r#"
inline fun use(x: Pair<String, Any>, block: (Pair<String, Any>) -> String): String = block(x)
fun custom(x: Pair<String, Any>): String = use(x) { (name, value) ->
    val v = value.toString()
    val job = v.trim()
    "$name:$job"
}
inline fun useWithSuffix(x: Pair<String, Any>, suffix: String, block: (Pair<String, Any>, String) -> String): String =
    block(x, suffix)
fun mixed(x: Pair<String, Any>, suffix: String): String = useWithSuffix(x, suffix) { (name, value), tail ->
    val v = value.toString()
    "$name:$v:$tail"
}
"#,
        &["DestructuredSourceLambdaKt"],
    );
}

/// A dependency's inline function whose omitted default ends the call (`TODO()`) stores nothing
/// into the parameter, so kotlinc leaves no `$iv` local for it in the caller's table.
#[test]
fn an_omitted_default_that_throws_leaves_no_inlined_parameter_local() {
    let library = common::kotlinc_library(
        "package lvtfixture\ninline fun required(value: String = TODO()) = value\n",
    )
    .expect("reference compiler must build the inline fixture");
    let src = "import lvtfixture.required\nfun call(): String = required()\n";
    let dir = common::scratch_dir().expect("scratch directory");
    let reference_dir = dir.join("ref");
    let krusty_dir = dir.join("out");
    std::fs::create_dir_all(&reference_dir).expect("reference dir");
    std::fs::create_dir_all(&krusty_dir).expect("output dir");
    let source_path = dir.join("LvtThrowingDefault.kt");
    std::fs::write(&source_path, src).expect("write source");
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
        "-cp".to_string(),
        library.to_string_lossy().into_owned(),
        source_path.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc is provisioned");
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    let jdk = common::jdk_modules();
    let classes = common::compile_in_process(
        src,
        "LvtThrowingDefault",
        &[library, common::stdlib_jar()],
        Some(jdk.as_path()),
    )
    .expect("krusty compiles the caller");
    for (internal, bytes) in &classes {
        std::fs::write(krusty_dir.join(format!("{internal}.class")), bytes).expect("write class");
    }
    let table = |directory: &std::path::Path| {
        common::javap(&[
            "-p",
            "-c",
            "-l",
            "-cp",
            &directory.to_string_lossy(),
            "LvtThrowingDefaultKt",
        ])
        .expect("javap lists the class")
    };
    let want = table(&reference_dir);
    assert!(
        !want.contains("$iv"),
        "kotlinc's own table has no inlined local, spelled out so a reference change is visible:\n{want}"
    );
    assert_eq!(table(&krusty_dir), want);
    let _ = std::fs::remove_dir_all(dir);
}
