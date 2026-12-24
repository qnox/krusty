use super::common;

/// `import pkg.SomeEnum.entries` imports the enum's synthetic `entries` property, plain and under
/// an alias, as kotlinc binds it; the import list and the use site both resolve it.
#[test]
fn an_imported_enum_entries_property_resolves_at_its_use_site() {
    let source = include_str!("box_regressions/importedEnumEntriesProperty.kt");
    common::expect_box_same_as_kotlinc(source, "imported_enum_entries_property");
}

/// The explicit import outranks a property of the same name declared in the importing package.
#[test]
fn an_imported_enum_entries_property_outranks_a_same_package_property() {
    let source = include_str!("box_regressions/importedEnumEntriesBeatsTopLevelProperty.kt");
    common::expect_box_same_as_kotlinc(source, "imported_enum_entries_beats_top_level_property");
}
