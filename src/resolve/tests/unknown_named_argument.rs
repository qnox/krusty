//! An unknown argument name is reported the same way for every call origin.

use super::*;

#[test]
fn unknown_named_argument_diagnostic_is_consistent_across_call_origins() {
    // kotlinc names each unfilled required parameter, then the unknown argument name.
    // `known` leaves `b` unreported because that parameter has a default.
    let cases: &[(&str, &[&str])] = &[
        (
            "fun bad(): String = knownTop(z = \"x\")",
            &[
                "No value passed for parameter 'a'.",
                "No value passed for parameter 'b'.",
                "no parameter with name 'z' found.",
            ],
        ),
        (
            "fun bad(): String = \"\".known(z = 1)",
            &[
                "No value passed for parameter 'a'.",
                "no parameter with name 'z' found.",
            ],
        ),
        (
            "import test.tag\nfun bad(): String = \"\".tag(z = 1)",
            &[
                "No value passed for parameter 'a'.",
                "no parameter with name 'z' found.",
            ],
        ),
        (
            "class Outer { class Inner(val a: Int) }\n\
             fun bad(): Outer.Inner = Outer.Inner(z = 1)",
            &[
                "No value passed for parameter 'a'.",
                "no parameter with name 'z' found.",
            ],
        ),
    ];
    for (source, expected) in cases {
        let (_, _, diagnostics) = retained_platform_analysis(source, Box::new(FakeMemberPlatform));
        let messages: Vec<_> = diagnostics
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect();
        assert_eq!(messages, *expected, "{source}");
        let unknown = diagnostics
            .diags
            .iter()
            .find(|diagnostic| diagnostic.msg == "no parameter with name 'z' found.")
            .expect("unknown-name diagnostic");
        assert_eq!(
            &source[unknown.span.lo as usize..unknown.span.hi as usize],
            "z"
        );
    }
}
