//! Run the saved-root fixture with the platform linkers that build standalone runtime probes.

use super::*;
use std::collections::BTreeSet;

const DRIVER: &str = "parked_thread_roots";

#[test]
fn a_parked_platform_thread_keeps_its_roots_during_collection() {
    let scratch = common::scratch_dir().expect("platform driver scratch directory");
    let compiler = std::env::var_os("KRUSTY_RUNTIME_CC").unwrap_or_else(|| "clang".into());
    let compiler = Path::new(&compiler);
    let macos = scratch.join("parked-macos");
    let objects = compile_objects(compiler, &scratch, "arm64-apple-macos11");
    checked(
        Command::new(compiler)
            .args(objects)
            .args([
                "-nostartfiles",
                "-Wl,-e,_kt_process_start",
                "-Wl,-dead_strip",
                "-o",
            ])
            .arg(&macos),
    );

    let output = Command::new(macos).output().expect("run the macOS driver");
    compare_driver_transcript(DRIVER, driver_payload(DRIVER, &output), &[]);

    // A native macOS run needs only clang. Run the same fixture as a Windows executable when
    // Wine and the COFF import-library tools are provisioned on this host.
    if windows_tools_available(compiler) {
        run_windows_driver(compiler, &scratch);
    }
}

fn windows_tools_available(compiler: &Path) -> bool {
    [
        PathBuf::from("wine"),
        llvm_tool(compiler, "llvm-dlltool"),
        llvm_tool(compiler, "llvm-nm"),
    ]
    .iter()
    // llvm-dlltool prints usage and exits unsuccessfully for --version.
    .all(|tool| Command::new(tool).arg("--version").output().is_ok())
}

fn run_windows_driver(compiler: &Path, scratch: &Path) {
    let windows = scratch.join("parked-windows.exe");
    let objects = compile_objects(compiler, scratch, "x86_64-pc-windows-msvc");
    link_windows(compiler, scratch, &objects, &windows);
    let prefix = scratch.join("wine");
    let wine = |program| {
        let mut command = Command::new("wine");
        command
            .env("WINEDEBUG", "-all")
            .env("WINEPREFIX", &prefix)
            .env("MVK_CONFIG_LOG_LEVEL", "0");
        command.arg(program);
        command
    };
    checked(wine(Path::new("wineboot")).arg("--init"));
    let output = wine(&windows)
        .output()
        .expect("run the Windows driver under Wine");
    compare_driver_transcript(DRIVER, driver_payload(DRIVER, &output), &[]);
}

fn compile_objects(compiler: &Path, scratch: &Path, target: &str) -> Vec<PathBuf> {
    let runtime = runtime_dir();
    let mut sources: Vec<_> = fs::read_dir(&runtime)
        .expect("read runtime sources")
        .map(|entry| entry.expect("runtime source").path())
        .filter(|file| {
            file.extension().is_some_and(|ext| ext == "c")
                && !file
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("krusty_posix")
        })
        .collect();
    sources.sort();
    sources.push(function_protocol_stubs());
    sources.push(driver_dir().join(format!("{DRIVER}.c")));
    let dir = scratch.join(target);
    fs::create_dir(&dir).expect("create object directory");
    sources
        .into_iter()
        .map(|source| {
            let object = dir.join(source.file_name().unwrap()).with_extension("o");
            checked(
                Command::new(compiler)
                    .arg(format!("--target={target}"))
                    .args([
                        "-std=c11",
                        "-ffreestanding",
                        "-fno-stack-protector",
                        "-ffunction-sections",
                        "-fdata-sections",
                        "-O2",
                        "-Wall",
                        "-Werror",
                    ])
                    .arg("-I")
                    .arg(&runtime)
                    .arg("-c")
                    .arg(source)
                    .arg("-o")
                    .arg(&object),
            );
            object
        })
        .collect()
}

fn link_windows(compiler: &Path, scratch: &Path, objects: &[PathBuf], output: &Path) {
    let symbols = checked(
        Command::new(llvm_tool(compiler, "llvm-nm"))
            .arg("--undefined-only")
            .args(objects),
    );
    let symbols = String::from_utf8(symbols.stdout).expect("LLVM symbol listing is UTF-8");
    let imports: BTreeSet<_> = symbols
        .lines()
        .filter_map(|line| line.trim().strip_prefix("U __imp_"))
        .collect();
    let mut libs = Vec::new();
    for dll in ["KERNEL32", "SHELL32", "API-MS-WIN-CORE-SYNCH-L1-2-0"] {
        let definition = scratch.join(format!("{dll}.def"));
        let lib = scratch.join(format!("{dll}.lib"));
        let mut contents = format!("LIBRARY {dll}.dll\nEXPORTS\n");
        for symbol in imports
            .iter()
            .filter(|&&name| import_library(name) == dll)
        {
            contents.push_str(symbol);
            contents.push('\n');
        }
        fs::write(&definition, contents).expect("write runtime import definitions");
        checked(
            Command::new(llvm_tool(compiler, "llvm-dlltool"))
                .args(["-m", "i386:x86-64", "-d"])
                .arg(definition)
                .arg("-l")
                .arg(&lib),
        );
        libs.push(lib);
    }
    let libdir = checked(Command::new("rustc").args(["--print", "target-libdir"]));
    let libdir = String::from_utf8(libdir.stdout).expect("Rust library directory is UTF-8");
    let libdir = Path::new(libdir.trim());
    let linker = libdir.parent().unwrap().join("bin/gcc-ld/lld-link");
    let sysroot = checked(Command::new("rustc").args(["--print", "sysroot"]));
    let sysroot = String::from_utf8(sysroot.stdout).expect("Rust sysroot is UTF-8");
    checked(
        Command::new(linker)
            .env("DYLD_LIBRARY_PATH", Path::new(sysroot.trim()).join("lib"))
            .args([
                "/entry:kt_process_start",
                "/subsystem:console",
                "/nodefaultlib",
                "/opt:ref",
            ])
            .arg(format!("/out:{}", output.display()))
            .args(objects)
            .args(libs),
    );
}

/// The DLL a Windows import comes from.
fn import_library(name: &str) -> &'static str {
    match name {
        "CommandLineToArgvW" => "SHELL32",
        "WaitOnAddress" | "WakeByAddressAll" | "WakeByAddressSingle" => {
            "API-MS-WIN-CORE-SYNCH-L1-2-0"
        }
        _ => "KERNEL32",
    }
}

fn llvm_tool(compiler: &Path, name: &str) -> PathBuf {
    let beside_compiler = compiler.with_file_name(name);
    if beside_compiler.is_file() {
        beside_compiler
    } else {
        PathBuf::from(name)
    }
}

fn checked(command: &mut Command) -> Output {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?} exited {}:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
