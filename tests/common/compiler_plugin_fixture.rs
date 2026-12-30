//! Differential fixtures for kotlinc compiler plugins krusty reimplements natively: each fixture
//! compiles the same sources with the same `-Xplugin`/`-P` switches through kotlinc and through the
//! krusty binary, then requires the same class files byte for byte and `box()` returning `OK`.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::common;
use super::compiler_plugin_reference::join_classpath;
pub use super::compiler_plugin_reference::{
    classes_in, kotlinc_plugin_jar, plugin_switches, PluginFixture,
};

impl PluginFixture {
    /// Build `sources` with kotlinc, which must reject them; its diagnostics, with the fixture
    /// directory spelled `<fixture>`.
    pub fn kotlinc_rejects(
        &self,
        unit: &str,
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        switches: &[String],
    ) -> String {
        let files = self.write(sources, unit);
        let mut arguments = switches.to_vec();
        if !classpath.is_empty() {
            arguments.extend(["-cp".to_string(), join_classpath(classpath)]);
        }
        let out = self.dir.join(unit).join("kotlinc");
        arguments.extend(["-d".to_string(), out.display().to_string()]);
        arguments.extend(files);
        let (code, diagnostics) =
            common::kotlinc_compile(&arguments).expect("the reference compiler runs");
        assert_ne!(code, 0, "kotlinc must reject {unit}");
        self.normalized(&diagnostics)
    }

    /// `diagnostics` without `info:` notes, the fixture directory spelled `<fixture>` whether a
    /// compiler printed it absolute or relative to the working directory.
    fn normalized(&self, diagnostics: &str) -> String {
        let absolute = self.dir.to_string_lossy().into_owned();
        let relative = std::env::current_dir()
            .ok()
            .and_then(|cwd| self.dir.strip_prefix(cwd).ok().map(Path::to_path_buf))
            .map(|dir| dir.to_string_lossy().into_owned());
        diagnostics
            .lines()
            .filter(|line| !line.starts_with("info: "))
            .map(|line| {
                let line = line.replace(&absolute, "<fixture>");
                let line = match &relative {
                    Some(relative) => line.replace(relative, "<fixture>"),
                    None => line,
                };
                line + "\n"
            })
            .collect()
    }

    /// Build `sources` with the krusty binary into `<unit>/krusty`.
    pub fn krusty(
        &self,
        unit: &str,
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        switches: &[String],
    ) -> PathBuf {
        let (code, diagnostics) = self.run_krusty(unit, sources, classpath, switches);
        assert_eq!(code, Some(0), "krusty rejected {unit}: {diagnostics}");
        self.dir.join(unit).join("krusty")
    }

    /// Build `sources` with the krusty binary, which must reject them; its diagnostics, with the
    /// fixture directory spelled `<fixture>` and without the `info:` notes it prints first.
    pub fn krusty_rejects(
        &self,
        unit: &str,
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        switches: &[String],
    ) -> String {
        let (code, diagnostics) = self.run_krusty(unit, sources, classpath, switches);
        assert_eq!(code, Some(1), "krusty must reject {unit}: {diagnostics}");
        self.normalized(&diagnostics)
    }

    /// Build `sources` with the krusty binary, whose native plugin pass must refuse them: valid
    /// source kotlinc compiles, which krusty reports with its plugin-refusal exit status (3) and
    /// not as a compile error. Its diagnostics, as [`Self::krusty_rejects`] returns them.
    pub fn krusty_refuses(
        &self,
        unit: &str,
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        switches: &[String],
    ) -> String {
        let (code, diagnostics) = self.run_krusty(unit, sources, classpath, switches);
        assert_eq!(code, Some(3), "krusty must refuse {unit}: {diagnostics}");
        self.normalized(&diagnostics)
    }

    fn run_krusty(
        &self,
        unit: &str,
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        switches: &[String],
    ) -> (Option<i32>, String) {
        let files = self.write(sources, unit);
        let out = self.dir.join(unit).join("krusty");
        let mut command = Command::new(common::krusty_binary());
        if !classpath.is_empty() {
            command.args(["-cp", &join_classpath(classpath)]);
        }
        let result = command
            .args(switches)
            .arg("-d")
            .arg(&out)
            .args(files)
            .output()
            .expect("run krusty");
        (
            result.status.code(),
            String::from_utf8_lossy(&result.stderr).into_owned(),
        )
    }
}

/// Every class kotlinc emitted, and no other, with identical bytes; then `box()` on krusty's output.
pub fn assert_same_classes_and_box(reference: &Path, krusty: &Path, runtime: &[PathBuf]) {
    let actual = assert_same_classes(reference, krusty);
    let box_class = common::find_box_class(&actual).expect("a class declaring box()");
    assert_eq!(
        common::run_box(&actual, &box_class, runtime).as_deref(),
        Some("OK")
    );
}

/// Every class kotlinc emitted, and no other, with identical bytes; krusty's classes.
pub fn assert_same_classes(reference: &Path, krusty: &Path) -> Vec<(String, Vec<u8>)> {
    let expected = classes_in(reference);
    let actual = classes_in(krusty);
    assert_eq!(
        actual.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        expected.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        "krusty emitted a different class set"
    );
    for ((name, actual), (_, expected)) in actual.iter().zip(&expected) {
        assert!(actual == expected, "{name}.class differs from kotlinc's");
    }
    actual
}
