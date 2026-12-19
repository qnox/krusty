//! Regression: the function-type-supertype lookahead must stop at the closing `}` of the enclosing
//! class body. It previously decremented past a depth-0 `}` into the following declaration and
//! misread an unrelated `->` (a `when` arm or a lambda) as this supertype's function-type arrow,
//! which corrupted the class (its `Base()` constructor call was dropped) and made the file skip.

use crate::common;

#[test]
fn sealed_nested_class_before_when() {
    check("sealed/simple.kt");
}

fn check(rel: &str) {
    match common::run_box_corpus_case(rel) {
        Some(s) => assert_eq!(s, "OK", "{rel}"),
        None => panic!("unexpectedly skipped: {rel}"),
    }
}
