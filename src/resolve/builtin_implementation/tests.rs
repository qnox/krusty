use crate::diag::DiagSink;
use crate::features::Session;
use crate::frontend::{PlatformProvider, SourceInput};
use crate::jvm::classpath::Classpath;
use crate::jvm::jvm_libraries::JvmLibraries;

#[test]
fn a_unit_that_selects_no_dependency_member_derives_no_builtin_facts() {
    let classpath = std::sync::Arc::new(Classpath::new(crate::toolchain::jvm_classpath_jars_for(
        "// WITH_STDLIB",
    )));
    let platform = PlatformProvider::jvm(Box::new(
        JvmLibraries::new(classpath).expect("JVM provider initialization"),
    ));
    let mut diagnostics = DiagSink::new();
    let analysis = crate::frontend::analyze_source_set_in(
        &[SourceInput::kotlin("fun one(): Int = 1\n").with_file_stem("NoMembers")],
        platform,
        &Session::default(),
        &mut diagnostics,
    );

    assert!(diagnostics.diags.is_empty(), "{:?}", diagnostics.diags);
    let info = analysis.types[0].as_ref().expect("checked source");
    assert_eq!(info.external_member_facts.builtin_implementations.len(), 0);
}
