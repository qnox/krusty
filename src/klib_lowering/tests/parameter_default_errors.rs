//! The override walk's refusal reaches the emission walk with its own message.

use crate::klib_libraries::malformed_override;

#[test]
fn a_malformed_parameter_default_owner_preserves_the_override_walk_error_in_emission() {
    for (overridden, expected) in [
        (None, "an override names a declaration that is not a member"),
        (
            Some("missing"),
            "an overridden declaration reaches no serialized declaration",
        ),
    ] {
        let (bodies, caller) = malformed_override(overridden, expected);
        for _ in 0..2 {
            assert_eq!(
                crate::klib_lowering::emitted_body(&bodies, &caller).err(),
                Some(expected)
            );
            assert_eq!(
                bodies.emitted_body_objects(&caller, crate::klib_lowering::EMITTED_CALL_FORMS),
                Err(expected)
            );
        }
    }
}
