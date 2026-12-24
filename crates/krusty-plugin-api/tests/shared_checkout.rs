use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Checkouts(PathBuf);

impl Checkouts {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "krusty-plugin-api-checkouts-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root.canonicalize().unwrap())
    }

    fn write(&self, name: &str, field: &str, probe_crate: &str) -> PathBuf {
        let root = self.0.join(name);
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::create_dir(root.join(".cargo")).unwrap();
        fs::write(
            root.join(".cargo/config.toml"),
            include_str!("../../../.cargo/config.toml"),
        )
        .unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"checkout-consumer\"\nversion = \"0.0.1\"\nedition = \"2021\"\n\
             [dependencies]\nkrusty-core = { path = \"crates/krusty-core\" }\nkrusty-plugin-api = { path = \"crates/krusty-plugin-api\" }\n\
             [workspace]\nmembers = [\"crates/krusty-plugin-api\", \"crates/krusty-core\"]\n",
        )
        .unwrap();
        // Distinct compatible checkouts publish distinct APIs. Copy the actual crates, laid out as
        // the workspace lays them out, so a cache-identity fix must live in production code.
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        fs::copy(
            crates.parent().unwrap().join("kotlin-versions"),
            root.join("kotlin-versions"),
        )
        .unwrap();
        for krate in ["krusty-plugin-api", "krusty-core"] {
            copy_crate(&crates.join(krate), &root.join("crates").join(krate));
        }
        let source = root.join("crates").join(probe_crate).join("src");
        let library = fs::read_to_string(source.join("lib.rs")).unwrap();
        fs::write(
            source.join("lib.rs"),
            format!("{library}\npub struct CheckoutProbe {{ pub {field}: u8 }}\n"),
        )
        .unwrap();
        let probe_module = probe_crate.replace('-', "_");
        fs::write(
            root.join("src/main.rs"),
            format!(
                "fn main() {{\n\
                 let value = {probe_module}::CheckoutProbe {{ {field}: 1 }};\n\
                 println!(\"{field}:{{}}\", value.{field});\n\
                 }}\n"
            ),
        )
        .unwrap();
        older_source_times(&root);
        root
    }

    fn write_root_build(&self, name: &str, diagnostics: bool) -> PathBuf {
        let root = self.0.join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir(root.join(".cargo")).unwrap();
        fs::write(
            root.join(".cargo/config.toml"),
            include_str!("../../../.cargo/config.toml"),
        )
        .unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"root-build-checkout\"\nversion = \"0.0.1\"\n\
             edition = \"2021\"\n[workspace]\n\
             [profile.dev]\ndebug = 0\nincremental = false\n",
        )
        .unwrap();
        let script = include_str!("../../../build.rs");
        let diagnostic_build = "if let Err(error) = generate_diagnostic_names() {";
        assert_eq!(script.matches(diagnostic_build).count(), 1);
        fs::write(
            root.join("build.rs"),
            if diagnostics {
                script.to_string()
            } else {
                // The older checkout predates diagnostic generation in the build entry point.
                script.replace(
                    diagnostic_build,
                    "if let Err(error) = Ok::<(), String>(()) {",
                )
            },
        )
        .unwrap();
        if diagnostics {
            fs::create_dir_all(root.join("src/diag/releases")).unwrap();
            fs::write(
                root.join("src/diag/releases/fixture.diagnostics.tsv"),
                "CHECKOUT_DIAGNOSTIC\n",
            )
            .unwrap();
        }
        fs::write(
            root.join("src/main.rs"),
            "fn main() { println!(\"{}\", env!(\"CARGO_MANIFEST_DIR\")); }\n",
        )
        .unwrap();
        older_source_times(&root);
        root
    }
}

/// A crate's manifest and sources; its tests and build output stay behind.
fn copy_crate(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    fs::copy(from.join("Cargo.toml"), to.join("Cargo.toml")).unwrap();
    copy_tree(&from.join("src"), &to.join("src"));
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

fn older_source_times(directory: &Path) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            older_source_times(&entry.path());
        } else {
            fs::File::options()
                .write(true)
                .open(entry.path())
                .unwrap()
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1)),
                )
                .unwrap();
        }
    }
}

impl Drop for Checkouts {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn run(checkout: &Path, target: &Path, field: &str) {
    let mut command = Command::new(env!("CARGO"));
    command
        .current_dir(checkout)
        .args(["run", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_BUILD_JOBS", "1");
    // These independent fixtures exercise Cargo's own cache, not the parent
    // compiler's coverage flags or compiler wrappers.
    for variable in [
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
    ] {
        command.env_remove(variable);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "checkout {field}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{field}:1\n")
    );
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
}

#[test]
fn shared_target_rebuilds_plugin_api_when_checkout_changes() {
    assert_checkout_switch("krusty-plugin-api");
}

#[test]
fn shared_target_rebuilds_core_when_checkout_changes() {
    assert_checkout_switch("krusty-core");
}

fn assert_checkout_switch(probe_crate: &str) {
    let checkouts = Checkouts::new();
    // Create both before either build: a sibling's older mtimes cannot prove its contents match.
    let first = checkouts.write("first", "first", probe_crate);
    let second = checkouts.write("second", "second", probe_crate);
    let target = checkouts.0.join("target");
    run(&first, &target, "first");
    run(&second, &target, "second");
    let binary = target
        .join("debug")
        .join(format!("checkout-consumer{}", std::env::consts::EXE_SUFFIX));
    let second_built = fs::metadata(&binary).unwrap().modified().unwrap();
    run(&second, &target, "second");
    assert_eq!(
        fs::metadata(&binary).unwrap().modified().unwrap(),
        second_built
    );
    run(&first, &target, "first");
    let first_built = fs::metadata(&binary).unwrap().modified().unwrap();
    run(&first, &target, "first");
    assert_eq!(
        fs::metadata(&binary).unwrap().modified().unwrap(),
        first_built
    );
}

fn run_root_build(checkout: &Path, target: &Path) -> SystemTime {
    let mut command = Command::new(env!("CARGO"));
    command
        .current_dir(checkout)
        .args(["run", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_BUILD_JOBS", "1")
        .env("KRUSTY_RUNTIME_CC", checkout.join("no-runtime-compiler"));
    for variable in [
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
    ] {
        command.env_remove(variable);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "checkout {}: {}",
        checkout.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        checkout.to_str().unwrap()
    );
    fs::metadata(target.join("debug").join(format!(
        "root-build-checkout{}",
        std::env::consts::EXE_SUFFIX
    )))
    .unwrap()
    .modified()
    .unwrap()
}

#[test]
fn shared_target_recompiles_root_build_script_when_checkout_changes() {
    let checkouts = Checkouts::new();
    let newer = checkouts.write_root_build("newer", true);
    let older = checkouts.write_root_build("older", false);
    let target = checkouts.0.join("root-target");
    let newer_built = run_root_build(&newer, &target);
    assert_eq!(run_root_build(&newer, &target), newer_built);
    let older_built = run_root_build(&older, &target);
    assert_eq!(run_root_build(&older, &target), older_built);
    let newer_rebuilt = run_root_build(&newer, &target);
    assert_eq!(run_root_build(&newer, &target), newer_rebuilt);
}
