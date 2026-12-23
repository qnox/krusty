//! A block-body function whose written result type did not resolve still needs a `return`:
//! kotlinc reports `NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY` beside the unresolved reference. The
//! complete reports are compared with kotlinc's, names included.

use super::common;

#[test]
fn an_unresolved_result_type_still_requires_a_return() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "Main.kt",
            "fun function(): Missing { }\n\
             fun argument(): List<Missing> { }\n\
             val property: Missing\n\
             \x20   get() { }\n\
             class Member { fun member(): Gone { } }\n\
             fun returns(): Missing { return TODO() }\n\
             fun throws(): Missing { throw Exception() }\n\
             fun conditional(): Missing { if (true) return TODO() }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}
