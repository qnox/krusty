//! A callable reference reaches its use as its carrier class, cast only to what the consumer
//! reads: `Function1` for a function-typed parameter or local, `KFunction` for a reference-typed
//! local or result, and nothing for `Any`. A `KFunctionN` result is signed `KFunction<R>`, its one
//! JVM type argument being the reference's result.

use super::common;

const REFERENCES: &str =
    include_str!("box_regressions/aReferenceCastForItsConsumerRunsLikeKotlinc.kt");

const FUNCTIONS: [&str; 6] = [
    "toAny",
    "toFunction",
    "throughReference",
    "unboundToAny",
    "throughFunction",
    "returned",
];

#[test]
fn a_reference_is_cast_only_to_what_its_consumer_reads() {
    let pair = common::ModuleClassPair::compile(&[("References.kt", REFERENCES)], "ReferencesKt");
    for function in FUNCTIONS {
        let (kotlinc, krusty) = pair.method_code("ReferencesKt", function);
        assert_eq!(krusty, kotlinc, "{function}");
    }
    let (kotlinc, krusty) = (declarations(&pair.kotlinc), declarations(&pair.krusty));
    assert_eq!(krusty, kotlinc);
}

/// The generic method declarations javap reads from each `Signature`.
fn declarations(bytes: &[u8]) -> String {
    let work = common::scratch_dir().expect("cannot allocate disassembly fixture");
    let path = work.join("ReferencesKt.class");
    std::fs::write(&path, bytes).expect("write class for disassembly");
    let text = common::javap(&["-p", &path.to_string_lossy()]).expect("javap unavailable");
    let _ = std::fs::remove_dir_all(work);
    text.lines()
        .filter(|line| line.contains('('))
        .collect::<Vec<_>>()
        .join("\n")
}
