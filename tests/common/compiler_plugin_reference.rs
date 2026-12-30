//! The reference side of a compiler-plugin fixture: kotlinc's plugin jars, and one compilation by
//! kotlinc.

use std::path::{Path, PathBuf};

use super::common;

/// The jar of the reference distribution's compiler plugin called `name`
/// (`allopen-compiler-plugin.jar`, …).
pub fn kotlinc_plugin_jar(name: &str) -> PathBuf {
    let jar = common::kotlinc_lib_dir()
        .expect("the reference kotlinc distribution is provisioned")
        .join(name);
    assert!(
        jar.is_file(),
        "the reference distribution ships {}",
        jar.display()
    );
    jar
}

/// `-Xplugin=<jar>` followed by `-P plugin:<id>:<option>` for each option.
pub fn plugin_switches(jar: &str, plugin_id: &str, options: &[&str]) -> Vec<String> {
    let mut switches = vec![format!("-Xplugin={}", kotlinc_plugin_jar(jar).display())];
    for option in options {
        switches.extend(["-P".to_string(), format!("plugin:{plugin_id}:{option}")]);
    }
    switches
}

pub(super) fn join_classpath(entries: &[PathBuf]) -> String {
    std::env::join_paths(entries)
        .expect("classpath entries contain no separator")
        .to_string_lossy()
        .into_owned()
}

/// The `.class` files under `dir`, keyed by their path relative to it, in path order.
pub fn classes_in(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.map(|entry| entry.expect("readable output entry").path()) {
            if entry.is_dir() {
                walk(base, &entry, out);
            } else if entry
                .extension()
                .is_some_and(|extension| extension == "class")
            {
                let relative = entry
                    .strip_prefix(base)
                    .expect("entry under the output")
                    .with_extension("");
                let name = relative.to_string_lossy().replace('\\', "/");
                out.push((name, std::fs::read(&entry).expect("read the class file")));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort_by(|left, right| left.0.cmp(&right.0));
    out
}

/// One compilation, built by kotlinc and by the krusty binary from the same sources and switches.
pub struct PluginFixture {
    pub(super) dir: PathBuf,
}

impl PluginFixture {
    /// A fresh scratch directory for the fixture called `name`.
    pub fn new(name: &str) -> PluginFixture {
        let dir = common::scratch_dir()
            .expect("a scratch directory")
            .join(format!("compiler-plugin-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the fixture directory");
        PluginFixture { dir }
    }

    pub(super) fn write(&self, sources: &[(&str, &str)], unit: &str) -> Vec<String> {
        let source_dir = self.dir.join(unit).join("src");
        std::fs::create_dir_all(&source_dir).expect("create the source directory");
        sources
            .iter()
            .map(|(name, text)| {
                let path = source_dir.join(name);
                std::fs::write(&path, text).expect("write a fixture source");
                path.display().to_string()
            })
            .collect()
    }

    /// Build `sources` with kotlinc into `<unit>/kotlinc`.
    pub fn kotlinc(
        &self,
        unit: &str,
        sources: &[(&str, &str)],
        classpath: &[PathBuf],
        switches: &[String],
    ) -> PathBuf {
        let files = self.write(sources, unit);
        let out = self.dir.join(unit).join("kotlinc");
        let mut arguments = switches.to_vec();
        if !classpath.is_empty() {
            arguments.extend(["-cp".to_string(), join_classpath(classpath)]);
        }
        arguments.extend(["-d".to_string(), out.display().to_string()]);
        arguments.extend(files);
        let (code, diagnostics) =
            common::kotlinc_compile(&arguments).expect("the reference compiler runs");
        assert_eq!(code, 0, "kotlinc rejected {unit}: {diagnostics}");
        out
    }
}
