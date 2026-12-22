//! Diagnostic parity for qualified paths rooted at inherited nested classifiers.

#[test]
fn inherited_nested_classifier_suffix_does_not_inherit_from_root_superclass() {
    let source = "open class DirBase { class Sub }\n\
                  open class Base { open class Dir : DirBase() }\n\
                  class Child : Base() { fun f(): Dir.Sub? = null }";
    let mut diagnostics = crate::diag::DiagSink::new();
    let (_, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
    assert!(info.is_none());

    assert_eq!(diagnostics.diags.len(), 1, "{:?}", diagnostics.diags);
    let diagnostic = &diagnostics.diags[0];
    assert_eq!(diagnostic.msg, "Unresolved reference 'Sub'.");
    assert_eq!(diagnostic.severity, crate::diag::Severity::Error);
    assert_eq!(
        &source[diagnostic.span.lo as usize..diagnostic.span.hi as usize],
        "Dir"
    );
}

#[test]
fn type_parameter_bound_does_not_inherit_dotted_nested_classifier() {
    let source = "open class Base { open class Dir { open class Sub } }\n\
                  class Child<T : Dir.Sub> : Base()";
    let mut diagnostics = crate::diag::DiagSink::new();
    let (_, _, info) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
    assert!(info.is_none());

    assert_eq!(diagnostics.diags.len(), 1, "{:?}", diagnostics.diags);
    let diagnostic = &diagnostics.diags[0];
    assert_eq!(diagnostic.msg, "Unresolved reference 'Dir'.");
    assert_eq!(diagnostic.severity, crate::diag::Severity::Error);
    assert_eq!(
        &source[diagnostic.span.lo as usize..diagnostic.span.hi as usize],
        "Dir"
    );
}
