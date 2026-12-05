//! A local whose type is the common type of two Java classes can name a class this compilation
//! does not provide. kotlinc reports that missing class at each use of the local. A member the
//! resolvable part does not declare is unresolved. Kotlin 2.5 also names the intersection.

use super::common;
use super::diagnostics_parity_support::complete_errors;

const STREAM_CALL: &str = "\
package p;
public interface StreamCall extends MethodCall {}
";

const INTERMEDIATE: &str = "\
package p;
public interface Intermediate extends StreamCall, TypeBeforeAware {}
";

const TERMINATOR: &str = "\
package p;
public interface Terminator extends StreamCall, TypeBeforeAware {}
";

const CHAIN: &str = "\
package p;
import java.util.List;
public interface Chain {
  List<Intermediate> getIntermediateCalls();
  Terminator getTerminationCall();
}
";

const USE: &str = "\
package p
fun look(chain: Chain) {
  val first = chain.intermediateCalls.firstOrNull() ?: chain.terminationCall
  val range = first.textRange
}
";

const METHOD_CALL: &str = "\
package p;
public interface MethodCall { String getTextRange(); }
";

fn assert_matches_kotlinc(sources: &[(&str, &str)]) {
    let stdlib = common::stdlib_jar();
    let result = common::compiler_diagnostics(sources, std::slice::from_ref(&stdlib));
    let observed = complete_errors(&result.krusty_stderr, true);
    let expected = complete_errors(&result.reference_stderr, true);
    assert!(
        !expected.is_empty(),
        "kotlinc reported no error:\n{}",
        result.reference_stderr
    );
    assert_eq!(
        observed.len(),
        expected.len(),
        "error count differs from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr,
        result.reference_stderr
    );
    assert_eq!(
        observed, expected,
        "inspection diagnostics differ from kotlinc.\nkrusty:\n{}\nkotlinc:\n{}",
        result.krusty_stderr, result.reference_stderr
    );
}

#[test]
fn a_local_intersection_names_a_missing_class() {
    assert_matches_kotlinc(&[
        ("p/StreamCall.java", STREAM_CALL),
        ("p/Intermediate.java", INTERMEDIATE),
        ("p/Terminator.java", TERMINATOR),
        ("p/Chain.java", CHAIN),
        ("Use.kt", USE),
    ]);
}

#[test]
fn a_member_on_the_resolvable_part_of_that_intersection_stays_resolved() {
    assert_matches_kotlinc(&[
        ("p/MethodCall.java", METHOD_CALL),
        ("p/StreamCall.java", STREAM_CALL),
        ("p/Intermediate.java", INTERMEDIATE),
        ("p/Terminator.java", TERMINATOR),
        ("p/Chain.java", CHAIN),
        ("Use.kt", USE),
    ]);
}
