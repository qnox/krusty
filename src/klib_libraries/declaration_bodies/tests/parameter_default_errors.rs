use super::super::fixtures::malformed_override;

#[test]
fn a_non_member_parameter_default_owner_preserves_the_override_walk_error() {
    malformed_override(None, "an override names a declaration that is not a member");
}

#[test]
fn an_unjoined_parameter_default_owner_preserves_the_override_walk_error() {
    malformed_override(
        Some("missing"),
        "an overridden declaration reaches no serialized declaration",
    );
}
