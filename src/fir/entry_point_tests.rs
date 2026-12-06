//! The entry point the frontend selects for each source unit and records in the module index.

use crate::diag::DiagSink;
use crate::features::Session;
use crate::libraries::EmptySymbolSource;
use crate::program_entry::MainEntryParameters;
use crate::source::SourceInput;

use super::*;

/// One analyzed source unit: its top-level functions in source order, each with its callable, and
/// the entry point the index recorded for it.
struct Unit {
    functions: Vec<(String, CallableId)>,
    entry: Option<ResolvedEntryPoint>,
    box_entry: Option<CallableId>,
}

impl Unit {
    fn names(&self) -> Vec<&str> {
        self.functions
            .iter()
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// The entry the test expects: the top-level function at `ordinal`, in `parameters` form.
    fn expected(
        &self,
        ordinal: usize,
        parameters: MainEntryParameters,
    ) -> Option<ResolvedEntryPoint> {
        Some(ResolvedEntryPoint {
            callable: self.functions[ordinal].1,
            parameters,
        })
    }
}

fn analyze(sources: &[&str]) -> Vec<Unit> {
    let stems = (0..sources.len())
        .map(|ordinal| format!("Entry{ordinal}"))
        .collect::<Vec<_>>();
    let inputs = sources
        .iter()
        .zip(&stems)
        .map(|(source, stem)| SourceInput::kotlin(source).with_file_stem(stem))
        .collect::<Vec<_>>();
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::default(),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    (0..sources.len())
        .map(|raw| {
            let source = SourceFileId::from_raw(raw as u32);
            let mut functions = index
                .source_inventory(source)
                .iter()
                .copied()
                .filter(|declaration| {
                    index
                        .declaration_anchor(*declaration)
                        .is_some_and(|anchor| {
                            anchor.owner.is_none() && anchor.kind == DeclarationKind::Function
                        })
                })
                .map(|declaration| {
                    (
                        index.source_order(declaration).expect("source order"),
                        index
                            .declaration_name(declaration)
                            .expect("name")
                            .to_owned(),
                        index
                            .callable_for_declaration(declaration)
                            .expect("callable")
                            .id,
                    )
                })
                .collect::<Vec<_>>();
            functions.sort_by_key(|(order, ..)| *order);
            Unit {
                functions: functions
                    .into_iter()
                    .map(|(_, name, callable)| (name, callable))
                    .collect(),
                entry: index.source_entry_point(source),
                box_entry: index.source_box_entry(source),
            }
        })
        .collect()
}

fn single(source: &str) -> Unit {
    analyze(&[source]).pop().expect("one unit")
}

#[test]
fn parameterless_main_is_the_entry_point() {
    let unit = single("fun helper() {}\nfun main() { helper() }\n");
    assert_eq!(unit.names(), ["helper", "main"]);
    assert_eq!(unit.entry, unit.expected(1, MainEntryParameters::None));
}

#[test]
fn main_with_arguments_is_the_entry_point() {
    let unit = single("fun main(args: Array<String>) {}\n");
    assert_eq!(unit.names(), ["main"]);
    assert_eq!(unit.entry, unit.expected(0, MainEntryParameters::Arguments));
}

#[test]
fn vararg_string_main_is_the_arguments_form() {
    let unit = single("fun main(vararg args: String) {}\n");
    assert_eq!(unit.names(), ["main"]);
    assert_eq!(unit.entry, unit.expected(0, MainEntryParameters::Arguments));
}

#[test]
fn main_with_arguments_is_selected_over_a_parameterless_main_in_the_same_unit() {
    let unit = single("fun main() {}\nfun main(args: Array<String>) {}\n");
    assert_eq!(unit.names(), ["main", "main"]);
    assert_eq!(unit.entry, unit.expected(1, MainEntryParameters::Arguments));
}

#[test]
fn each_unit_records_its_own_entry_point() {
    let units = analyze(&[
        "fun main() {}\n",
        "fun other() {}\nfun main(args: Array<String>) {}\n",
    ]);
    assert_eq!(
        units[0].entry,
        units[0].expected(0, MainEntryParameters::None)
    );
    assert_eq!(
        units[1].entry,
        units[1].expected(1, MainEntryParameters::Arguments)
    );
}

#[test]
fn main_taking_a_non_array_parameter_is_not_an_entry_point() {
    let unit = single("fun main(x: Int) {}\n");
    assert_eq!(unit.names(), ["main"]);
    assert_eq!(unit.entry, None);
}

#[test]
fn main_members_of_a_class_and_an_object_are_not_entry_points() {
    let unit = single(
        "class Host { fun main() {} }\nobject Launcher { fun main(args: Array<String>) {} }\n",
    );
    assert_eq!(unit.names(), Vec::<&str>::new());
    assert_eq!(unit.entry, None);
}

#[test]
fn a_generic_main_is_not_an_entry_point() {
    assert_eq!(single("fun <T> main() {}\n").entry, None);
}

#[test]
fn an_extension_main_is_not_an_entry_point() {
    assert_eq!(single("fun String.main() {}\n").entry, None);
}

#[test]
fn a_main_returning_a_value_is_not_an_entry_point() {
    assert_eq!(single("fun main(): Int = 0\n").entry, None);
}

#[test]
fn a_unit_without_main_has_no_entry_point() {
    let unit = single("fun box(): String = \"OK\"\n");
    assert_eq!(unit.names(), ["box"]);
    assert_eq!(unit.entry, None);
}

#[test]
fn a_nullable_string_array_parameter_is_the_arguments_form() {
    let unit = single("fun main(args: Array<String>?) {}\n");
    assert_eq!(unit.names(), ["main"]);
    assert_eq!(unit.entry, unit.expected(0, MainEntryParameters::Arguments));
}

#[test]
fn an_array_of_nullable_strings_is_not_an_entry_point() {
    let unit = single("fun main(args: Array<String?>) {}\n");
    assert_eq!(unit.names(), ["main"]);
    assert_eq!(unit.entry, None);
}

#[test]
fn an_array_of_non_string_elements_is_not_an_entry_point() {
    let unit = single("fun main(args: Array<Int>) {}\n");
    assert_eq!(unit.names(), ["main"]);
    assert_eq!(unit.entry, None);
}

#[test]
fn a_nullable_array_main_in_two_units_of_one_package_does_not_conflict() {
    // kotlinc 2.4.20 accepts these two files: each `main` is its file's entry point, which is
    // file-local, so the two do not conflict. `analyze` asserts that no diagnostic is reported.
    let units = analyze(&[
        "package app\nfun main(args: Array<String>?) {}\n",
        "package app\nfun main(args: Array<String>?) {}\n",
    ]);
    assert_eq!(
        units[0].entry,
        units[0].expected(0, MainEntryParameters::Arguments)
    );
    assert_eq!(
        units[1].entry,
        units[1].expected(0, MainEntryParameters::Arguments)
    );
}

#[test]
fn a_parameterless_box_returning_a_string_is_the_box_entry() {
    let unit = single("fun helper(): String = \"O\"\nfun box(): String = helper() + \"K\"\n");
    assert_eq!(unit.names(), ["helper", "box"]);
    assert_eq!(unit.box_entry, Some(unit.functions[1].1));
    assert_eq!(unit.entry, None);
}

#[test]
fn a_box_returning_a_nullable_string_is_the_box_entry() {
    let unit = single("fun box(): String? = \"OK\"\n");
    assert_eq!(unit.box_entry, Some(unit.functions[0].1));
}

#[test]
fn a_box_returning_an_expect_type_actualized_as_string_is_an_entry() {
    use crate::features::LangFeatures;
    use crate::source::SourceFragment;

    let common = SourceInput::kotlin("expect class ResultText\nexpect fun answer(): ResultText")
        .with_file_stem("Common")
        .with_fragment(SourceFragment::new(0, []).with_name("common"))
        .common();
    let platform = SourceInput::kotlin(
        "actual typealias ResultText = String\nactual fun answer(): ResultText = \"OK\"\nfun box() = answer()",
    )
    .with_file_stem("Platform")
    .with_fragment(SourceFragment::new(1, [0]).with_name("platform"));
    let mut features = LangFeatures::from_environment();
    features.enable("MultiPlatformProjects");
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[common, platform],
        crate::frontend::PlatformProvider::jvm(Box::new(EmptySymbolSource)),
        &Session::new(features, "entry"),
        &mut diagnostics,
    );
    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let index = analysis
        .streamed
        .as_ref()
        .expect("Pass 1 must finalize")
        .module
        .index();
    assert!(index.source_box_entry(SourceFileId::from_raw(1)).is_some());
}

#[test]
fn each_unit_records_its_own_box_entry() {
    let units = analyze(&[
        "package a\nfun box(): String = \"OK\"\n",
        "package b\nfun other() {}\nfun box(): String = \"OK\"\n",
        "package c\nfun other() {}\n",
    ]);
    assert_eq!(units[0].box_entry, Some(units[0].functions[0].1));
    assert_eq!(units[1].box_entry, Some(units[1].functions[1].1));
    assert_eq!(units[2].box_entry, None);
}

#[test]
fn a_box_of_another_shape_is_not_the_box_entry() {
    for source in [
        "fun box(x: Int): String = \"OK\"\n",
        "fun box(): Int = 0\n",
        "fun box(): Nothing = box()\n",
        "fun box(): Nothing? = null\n",
        "fun String.box(): String = this\n",
        "fun <T> box(): String = \"OK\"\n",
        "fun notBox(): String = \"OK\"\n",
    ] {
        assert_eq!(single(source).box_entry, None, "{source}");
    }
}

#[test]
fn member_and_local_boxes_are_not_the_box_entry() {
    let unit = single(
        "class Host { fun box(): String = \"OK\" }\n\
         object Launcher { fun box(): String = \"OK\" }\n\
         fun outer(): String { fun box(): String = \"OK\"; return box() }\n",
    );
    assert_eq!(unit.names(), ["outer"]);
    assert_eq!(unit.box_entry, None);
}
