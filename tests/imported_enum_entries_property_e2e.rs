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

/// A static field the Java enum declares under the name `entries` is the imported value; the
/// synthetic classifier property does not replace it.
#[test]
fn an_imported_java_static_entries_field_outranks_the_synthetic_property() {
    let java = [(
        "JEnumStaticField.java".into(),
        "package pkg;\n\
         public enum JEnumStaticField {\n\
         \x20   ;\n\
         \x20   public static final String entries = \"ENTRIES\";\n\
         }\n"
        .into(),
    )];
    let library = common::javac_compile(&java, &[])
        .map(|(dir, _)| dir)
        .expect("javac must compile the enum fixture");
    let classpath = vec![library, common::stdlib_jar()];
    let main = "import pkg.JEnumStaticField.entries\n\
        val unrelated = 0\n\
        fun box(): String = if (entries.length == 7) \"OK\" else \"fail: ${entries.length}\"\n";
    let result = common::compiler_diagnostics(&[("Main.kt", main)], &classpath);
    assert_eq!(
        result.reference_code, 0,
        "kotlinc rejected the fixture: {}",
        result.reference_stderr
    );
    assert_eq!(
        result.krusty_code, 0,
        "krusty rejected a kotlinc-valid fixture: {}{}",
        result.krusty_stdout, result.krusty_stderr
    );
    let jdk = common::jdk_modules();
    let classes = common::compile_in_process(main, "Main", &classpath, Some(jdk.as_path()))
        .expect("the accepted fixture must lower and emit");
    assert_eq!(
        common::run_box(&classes, "MainKt", &classpath).expect("box runner"),
        "OK"
    );
}
