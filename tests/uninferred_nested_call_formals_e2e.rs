//! A generic call passed as an argument whose own type variable nothing constrains.
//!
//! kotlinc completes the whole call tree at its root: the nested callee reports its open variable
//! and so does the enclosing call whose variable depends only on it. Each fixture goes through
//! both compilers and the complete reports are compared: message, position and order.

use super::common;

fn assert_same(stem: &str, source: &str, expected_count: usize) {
    let dir = common::scratch_dir().expect("scratch dir");
    let file = dir.join("Main.kt");
    std::fs::write(&file, source).expect("write the fixture");
    let reference_out = dir.join(format!("{stem}-reference"));
    std::fs::create_dir_all(&reference_out).expect("reference output directory");
    let (status, reference) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_out.to_string_lossy().into_owned(),
        "-cp".to_string(),
        common::stdlib_jar().to_string_lossy().into_owned(),
        file.to_string_lossy().into_owned(),
    ])
    .expect("reference kotlinc available");
    let out = std::process::Command::new(common::krusty_binary())
        .args(["-no-stdlib", "-cp"])
        .arg(common::stdlib_jar())
        .arg("-d")
        .arg(dir.join(format!("{stem}-krusty")))
        .arg(&file)
        .output()
        .expect("run krusty");
    let mut krusty = String::from_utf8_lossy(&out.stdout).into_owned();
    krusty.push_str(&String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        status != 0,
        !out.status.success(),
        "the compilers disagree on whether this source is rejected\nreference:\n{reference}\nkrusty:\n{krusty}"
    );
    let (reference, krusty) = (common::reported(&reference), common::reported(&krusty));
    assert_eq!(
        reference.len(),
        expected_count,
        "reference ledger: {reference:#?}"
    );
    assert_eq!(reference, krusty);
}

#[test]
fn an_open_nested_call_leaves_the_enclosing_variable_open_too() {
    assert_same(
        "open_nested",
        "fun <R> one(x: R): R = x\n\
         fun <T> select(vararg x: T): T = x[0]\n\
         fun f() {\n\
         \x20   val a = select(mutableSetOf(), mutableSetOf())\n\
         \x20   val b = one(mutableSetOf())\n\
         }\n",
        5,
    );
}

#[test]
fn a_nested_call_another_argument_constrains_is_not_open() {
    assert_same(
        "constrained_nested",
        "fun <R> one(x: R): R = x\n\
         fun <T> select(vararg x: T): T = x[0]\n\
         fun f() {\n\
         \x20   val c = one(mutableSetOf<Int>())\n\
         \x20   val d = select(mutableSetOf(), mutableSetOf<Int>())\n\
         \x20   val e: Set<Int> = one(mutableSetOf())\n\
         }\n",
        0,
    );
}

#[test]
fn an_expected_type_that_fixes_nothing_leaves_the_nested_variable_open() {
    // `Any` bounds the enclosing variable but says nothing of the nested call's element type, so
    // only that nested callee is reported; `Set<Int>` fixes it.
    assert_same(
        "expected_fixes_nothing",
        "fun <R> one(x: R): R = x\n\
         fun f() {\n\
         \x20   val a: Any = one(mutableSetOf())\n\
         \x20   val b: Set<Int> = one(mutableSetOf())\n\
         }\n",
        1,
    );
}

#[test]
fn nested_open_variables_are_reported_in_statement_and_loop_positions() {
    assert_same(
        "other_positions",
        "fun <R> one(x: R): R = x\n\
         fun <T> select(vararg x: T): T = x[0]\n\
         fun f(c: Boolean) {\n\
         \x20   select(mutableSetOf(), mutableSetOf())\n\
         \x20   while (c) {\n\
         \x20       one(mutableSetOf<Int>())\n\
         \x20       one(mutableSetOf())\n\
         \x20   }\n\
         }\n",
        5,
    );
}

#[test]
fn a_star_projected_expected_type_leaves_the_variable_open() {
    // `*` states only the variable's own bound, so it solves nothing; `out Number` bounds it.
    assert_same(
        "star_expected",
        "fun <R> one(x: R): R = x\n\
         class Box<out V>\n\
         fun <T> make(): Box<List<T>> = Box()\n\
         fun f() {\n\
         \x20   val a: Set<*> = mutableSetOf()\n\
         \x20   val b: List<*> = emptyList()\n\
         \x20   val c: Set<*> = one(mutableSetOf())\n\
         \x20   val d: List<out Number> = emptyList()\n\
         \x20   val e: Set<*> = mutableSetOf<Int>()\n\
         \x20   val g: Box<out List<String>> = make()\n\
         \x20   val h: Box<out List<*>> = make()\n\
         }\n",
        4,
    );
}
