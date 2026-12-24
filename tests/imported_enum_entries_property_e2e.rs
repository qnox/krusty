use super::common;

/// `import pkg.SomeEnum.entries` imports the enum's synthetic `entries` property, plain and under
/// an alias, as kotlinc binds it; the import list and the use site both resolve it.
#[test]
fn an_imported_enum_entries_property_resolves_at_its_use_site() {
    let source = include_str!("box_regressions/importedEnumEntriesProperty.kt");
    common::expect_box_same_as_kotlinc(source, "imported_enum_entries_property");
}
