//! The LLVM bitstream reader on bitcode LLVM wrote: what a C compiler emits for a small source,
//! and the `cstubs.bc` of the stock platform libraries of a Kotlin/Native distribution.

use super::interop::{c_compiler, Scratch};
use krusty_native::bitcode::{parse, Block};

const IDENTIFICATION_BLOCK: u32 = 13;
const MODULE_BLOCK: u32 = 8;
const FUNCTION_BLOCK: u32 = 12;
/// `MODULE_CODE_FUNCTION`: strtab offset, strtab size, type, calling convention, is-prototype, ….
const MODULE_CODE_FUNCTION: u32 = 8;
const IS_PROTOTYPE: usize = 4;

const SOURCE: &str = "\
int twice(int x) { return x + x; }
long total(const int *values, int count) {
    long sum = 0;
    for (int i = 0; i < count; i++) sum += twice(values[i]);
    return sum;
}
extern int external(int);
int forwards(int x) { return external(x); }
";

fn module(blocks: &[Block]) -> &Block {
    blocks
        .iter()
        .find(|block| block.id == MODULE_BLOCK)
        .expect("a module block")
}

/// A function body is a block of its own for every function the module defines, and a record of
/// the module for each function it defines or declares.
fn assert_bodies_match_definitions(blocks: &[Block], defined: Option<usize>) {
    let module = module(blocks);
    let bodies = module.blocks().filter(|b| b.id == FUNCTION_BLOCK).count();
    let definitions = module
        .records()
        .filter(|record| record.code == MODULE_CODE_FUNCTION)
        .filter(|record| record.operands.get(IS_PROTOTYPE) == Some(&0))
        .count();
    assert_eq!(bodies, definitions, "one body per defined function");
    if let Some(defined) = defined {
        assert_eq!(bodies, defined);
    }
}

#[test]
fn bitcode_a_c_compiler_writes_reads_as_its_blocks_and_function_bodies() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let scratch = Scratch::new();
    let source = scratch.0.join("module.c");
    std::fs::write(&source, SOURCE).expect("write the C source");
    let bitcode = scratch.0.join("module.bc");
    let output = std::process::Command::new(&compiler)
        .args(["-O1", "-c", "-emit-llvm", "-o"])
        .arg(&bitcode)
        .arg(&source)
        .output()
        .expect("run the C compiler");
    if !output.status.success() {
        // A compiler that cannot write bitcode (gcc) cannot make this fixture.
        return;
    }
    let blocks = parse(&std::fs::read(&bitcode).expect("read the bitcode")).expect("parse");
    assert!(blocks.iter().any(|block| block.id == IDENTIFICATION_BLOCK));
    assert_bodies_match_definitions(&blocks, Some(3));
}

#[test]
fn the_stock_platform_libraries_cstubs_read_with_one_body_per_defined_helper() {
    let Some(root) = crate::reference_recording_support::kotlin_native_root() else {
        return;
    };
    let platform = root.join("klib/platform/linux_x64");
    let mut read = 0;
    for library in std::fs::read_dir(&platform).expect("the platform libraries") {
        let stubs = library
            .expect("a library")
            .path()
            .join("default/targets/linux_x64/native/cstubs.bc");
        let Ok(bytes) = std::fs::read(&stubs) else {
            continue;
        };
        let blocks = parse(&bytes).unwrap_or_else(|error| panic!("{}: {error}", stubs.display()));
        assert_bodies_match_definitions(&blocks, None);
        read += 1;
    }
    assert!(read > 0, "the distribution carries cstubs.bc");
}
