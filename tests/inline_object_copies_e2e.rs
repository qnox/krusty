//! An inline body that constructs one object class several times regenerates a class for each
//! construction, as kotlinc does.

use super::common;

const PROGRAM: &str =
    include_str!("box_regressions/multimodule/DependencyReifiedLambdaKeptAsValue.kt");

/// The library and the main source of the shared program.
fn modules() -> (&'static str, &'static str) {
    let (_, modules) = PROGRAM
        .split_once("// MODULE: lib\n")
        .expect("the program declares its library");
    modules
        .split_once("// MODULE: main(lib)\n")
        .expect("the program declares its main module")
}

#[test]
fn each_construction_takes_its_own_copy_like_kotlinc() {
    let (lib, main) = modules();
    let library = common::classes_against_kotlinc_module(&[("Lib.kt", lib)]);
    assert_eq!(library.differences(), Vec::<String>::new());
    let classes = common::classes_against_kotlinc_lib("Main", &[("Lib.kt", lib)], main)
        .expect("the reference toolchain is provisioned");
    assert_eq!(classes.differences(), Vec::<String>::new());
}
