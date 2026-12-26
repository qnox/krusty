//! A write of `this.p` in an `init` block narrows later reads only where kotlinc does: it needs a
//! `val` and a value of the narrower type.

use super::common;
use super::diagnostics_parity_support::complete_errors;

#[test]
fn a_write_that_narrows_nothing_reports_kotlincs_complete_diagnostics() {
    const PRELUDE: &str = "class Token\nfun use(token: Token) {}\n";
    let cases = [
        "class Mutable {\n    var manager: Token?\n    init {\n        this.manager = Token()\n        use(manager)\n        use(this.manager)\n    }\n}\n",
        "class FromNullable(source: Token?) {\n    val manager: Token?\n    init {\n        this.manager = source\n        use(manager)\n        use(this.manager)\n    }\n}\n",
    ];
    let stdlib = common::stdlib_jar();
    for (index, case) in cases.iter().enumerate() {
        let source = format!("{PRELUDE}{case}");
        let file = format!("this_write_{index}.kt");
        let result = common::compiler_diagnostics(
            &[(file.as_str(), source.as_str())],
            std::slice::from_ref(&stdlib),
        );
        assert_ne!(result.reference_code, 0, "reference accepted {source:?}");
        assert_ne!(result.krusty_code, 0, "krusty accepted {source:?}");
        let mut observed = complete_errors(&result.krusty_stderr, true);
        observed.extend(complete_errors(&result.krusty_stdout, false));
        let expected = complete_errors(&result.reference_stderr, true);
        assert_eq!(expected.len(), 2, "reference diagnostics for {source:?}");
        assert_eq!(
            observed, expected,
            "complete diagnostic mismatch for {source:?}"
        );
    }
}
