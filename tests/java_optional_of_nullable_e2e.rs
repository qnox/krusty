//! `java.util.Optional.ofNullable` takes a nullable value and returns `Optional<T>`, not
//! `Optional<T?>!`. The nullability is the parameter's, so it does not become the type argument.

use super::common;
use super::diagnostics_parity_support::errors;

#[test]
fn optional_of_nullable_drops_the_argument_nullability() {
    let source = "import java.util.Optional\n\
                  import java.util.function.Consumer\n\
                  \n\
                  fun returned(result: String?): Optional<String> = Optional.ofNullable(result)\n\
                  fun fromNull(): Optional<String> = Optional.ofNullable(null)\n\
                  fun argument(cache: Consumer<Optional<String>>, result: String?) {\n\
                  \x20   cache.accept(Optional.ofNullable(result))\n\
                  }\n\
                  fun present(result: String?): Optional<String?> = Optional.ofNullable(result)\n";
    let result = common::compiler_diagnostics(
        &[("OptionalOfNullable.kt", source)],
        &[common::stdlib_jar()],
    );
    assert_ne!(
        result.reference_code, 0,
        "kotlinc rejects the nullable expectation"
    );
    assert_ne!(
        result.krusty_code, 0,
        "krusty rejects the nullable expectation"
    );
    let mut krusty = errors(&result.krusty_stderr);
    krusty.extend(errors(&result.krusty_stdout));
    let reference = errors(&result.reference_stderr);
    assert_eq!(krusty.len(), 1, "one diagnostic, got {krusty:?}");
    assert_eq!(
        reference.len(),
        1,
        "kotlinc emits one diagnostic: {reference:?}"
    );
    assert_eq!(krusty, reference);
    assert_eq!(
        krusty
            .iter()
            .map(|error| (
                error.file.as_str(),
                error.line,
                error.column,
                error.message.as_str()
            ))
            .collect::<Vec<_>>(),
        [(
            "OptionalOfNullable.kt",
            9,
            51,
            "return type mismatch: expected 'Optional<String?>', actual 'Optional<String>'."
        )]
    );
}
