//! The LLVM bitstream reader on bitcode LLVM wrote: what a C compiler emits for a small source,
//! and the `cstubs.bc` of the stock platform libraries of a Kotlin/Native distribution.

use super::interop::{c_compiler, Scratch};
use krusty_native::bitcode::{parse, translate, Block, Helper, Module};
use krusty_native::NativeTarget;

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

/// Wrappers that only call and return, the shape of a stub-mode cinterop helper: pointers, 32 and
/// 64 bit integers, doubles, a void call and a call that passes its own result on.
const WRAPPERS: &str = "\
extern int add(int, int);
extern long scale(long, double);
extern void record(const char *, int);
extern double halve(double);
extern void *identity(void *);
int wrapper_add(int a, int b) { return add(a, b); }
long wrapper_scale(long a, double b) { return scale(a, b); }
void wrapper_record(const char *name, int value) { record(name, value); }
double wrapper_quarter(double x) { return halve(halve(x)); }
void *wrapper_identity(void *p) { return identity(p); }
int wrapper_nested(int a) { return add(add(a, 1), a); }
";

const CALLEES: &str = "\
#include <stdio.h>
int add(int a, int b) { return a + b; }
long scale(long a, double b) { return (long)(a * b); }
void record(const char *name, int value) { printf(\"%s=%d\\n\", name, value); }
double halve(double x) { return x / 2; }
void *identity(void *p) { return p; }
";

const MAIN: &str = "\
#include <stdio.h>
int wrapper_add(int, int);
long wrapper_scale(long, double);
void wrapper_record(const char *, int);
double wrapper_quarter(double);
void *wrapper_identity(void *);
int wrapper_nested(int);
int main(void) {
    int slot = 0;
    printf(\"%d %ld %.3f %d\\n\", wrapper_add(40, 2), wrapper_scale(7, 2.5), wrapper_quarter(10.0),
           wrapper_nested(5));
    wrapper_record(\"x\", 9);
    printf(\"%d\\n\", wrapper_identity(&slot) == &slot);
    return 0;
}
";

fn run(compiler: &str, files: &[&std::path::Path], out: &std::path::Path) -> String {
    let status = std::process::Command::new(compiler)
        .args(files)
        .arg("-o")
        .arg(out)
        .output()
        .expect("link the program");
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    let run = std::process::Command::new(out).output().expect("run");
    assert!(run.status.success());
    String::from_utf8(run.stdout).expect("utf-8 output")
}

#[test]
fn translated_call_and_return_wrappers_behave_as_the_c_compilers_own() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let wrappers = scratch.0.join("wrappers.c");
    std::fs::write(&wrappers, WRAPPERS).unwrap();
    let callees = scratch.0.join("callees.c");
    std::fs::write(&callees, CALLEES).unwrap();
    let main = scratch.0.join("main.c");
    std::fs::write(&main, MAIN).unwrap();
    let bitcode = scratch.0.join("wrappers.bc");
    let made = std::process::Command::new(&compiler)
        .args(["-O1", "-c", "-emit-llvm", "-o"])
        .arg(&bitcode)
        .arg(&wrappers)
        .output()
        .expect("run the C compiler");
    if !made.status.success() {
        return;
    }
    let module = Module::parse(&std::fs::read(&bitcode).unwrap()).expect("decode the module");
    let object = translate(
        &module,
        &helpers(&[
            "wrapper_add",
            "wrapper_scale",
            "wrapper_record",
            "wrapper_quarter",
            "wrapper_identity",
            "wrapper_nested",
        ]),
        target,
    )
    .expect("translate the wrappers");
    let translated = scratch.0.join("translated.o");
    std::fs::write(&translated, object).unwrap();
    let from_c = run(
        &compiler,
        &[&wrappers, &callees, &main],
        &scratch.0.join("from_c"),
    );
    let from_bitcode = run(
        &compiler,
        &[&translated, &callees, &main],
        &scratch.0.join("from_bitcode"),
    );
    assert_eq!(from_c, "42 17 2.500 11\nx=9\n1\n");
    assert_eq!(from_bitcode, from_c);
}

#[test]
fn a_helper_with_control_flow_or_an_intrinsic_is_an_error_that_names_it() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "extern int sink(int);\nint pick(int a) { if (a > 3) return sink(a); return 0; }\nint popcount(long a) { return __builtin_popcountl(a); }\nvoid spin(void) { __asm__ volatile(\"pause\"); }\n",
    ) else {
        return;
    };
    let error =
        translate(&module, &helpers(&["pick"]), target).expect_err("a branch is not read yet");
    assert_eq!(error.helper, "pick");
    assert_eq!(
        error.to_string(),
        "cannot translate the C helper `pick`: its branch is not supported yet"
    );
    let error = translate(&module, &helpers(&["popcount"]), target).expect_err("an intrinsic");
    assert_eq!(
        error.to_string(),
        "cannot translate the C helper `popcount`: it calls the intrinsic `llvm.ctpop.i64`, which is not supported yet"
    );
    let error = translate(&module, &helpers(&["spin"]), target).expect_err("inline assembly");
    assert_eq!(
        error.to_string(),
        "cannot translate the C helper `spin`: it contains inline assembly `pause` with constraints `~{dirflag},~{fpsr},~{flags}`, which is not supported"
    );
    let error = translate(&module, &helpers(&["missing"]), target).expect_err("no such helper");
    assert_eq!(
        error.to_string(),
        "cannot translate the C helper `missing`: the library has no such function"
    );
}

#[test]
fn a_helper_whose_values_travel_by_an_attribute_is_refused_by_name() {
    // The attributes below are what the x86-64 C convention asks of these signatures.
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "struct S { long a, b, c, d; };\n\
         extern long g(struct S);\n\
         extern struct S make(void);\n\
         extern int add(int, int);\n\
         long by_value(struct S s) { return g(s); }\n\
         struct S returned(void) { return make(); }\n\
         int plain(int a, int b) { return add(a, b); }\n",
    ) else {
        return;
    };
    for (helper, attribute) in [("by_value", "byval"), ("returned", "sret")] {
        let error =
            translate(&module, &helpers(&[helper]), target).expect_err("a convention attribute");
        assert_eq!(
            error.to_string(),
            format!(
                "cannot translate the C helper `{helper}`: it passes or returns a value with the `{attribute}` attribute, which changes the calling convention"
            )
        );
    }
    translate(&module, &helpers(&["plain"]), target).expect("integers pass plainly");
}

#[test]
fn an_unrelated_string_constant_does_not_stop_a_helper_that_never_uses_it() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "const char text[] = \"unrelated\";\nextern int foo(int);\nint wrapper(int a) { return foo(a); }\nconst char *name(void) { return text; }\n",
    ) else {
        return;
    };
    translate(&module, &helpers(&["wrapper"]), target)
        .expect("a wrapper that never reads the string");
    let error =
        translate(&module, &helpers(&["name"]), target).expect_err("a global is not read yet");
    assert_eq!(
        error.to_string(),
        "cannot translate the C helper `name`: it uses a global or a constant that is not a number, which is not supported yet"
    );
}

#[test]
fn the_most_negative_64_bit_integer_keeps_its_value() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "extern long take(long, long);\nlong minimum(void) { return take(-9223372036854775807L - 1, 3); }\n",
    ) else {
        return;
    };
    let object = translate(&module, &helpers(&["minimum"]), target).expect("translate");
    let main = scratch.0.join("main.c");
    std::fs::write(
        &main,
        "#include <stdio.h>\nlong minimum(void);\nlong take(long a, long b) { return a + b; }\nint main(void) { printf(\"%ld\\n\", minimum()); return 0; }\n",
    )
    .unwrap();
    let translated = scratch.0.join("translated.o");
    std::fs::write(&translated, object).unwrap();
    assert_eq!(
        run(&compiler, &[&translated, &main], &scratch.0.join("out")),
        "-9223372036854775805\n"
    );
}

#[test]
fn a_helper_runs_without_waiting_only_when_everything_it_can_run_is_a_body_of_the_module() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "\
extern int sink(int);
extern void (*hook)(void);
static int twice(int x) { return x + x; }
int leaf(int a) { return a + 1; }
int through(int a) { return leaf(a) + leaf(twice(a)); }
int outside(int a) { return sink(a); }
int pointer(int a) { hook(); return a; }
extern volatile int flag;
int branch(int a) { while (!flag) {} return a; }
int select_only(int a) { return a > 3 ? 1 : 0; }
int popcount(long a) { return __builtin_popcountl(a); }
void spin(void) { __asm__ volatile(\"pause\"); }
int ping(int a);
int pong(int a) { return ping(a) + 1; }
int ping(int a) { return pong(a) - 1; }
",
    ) else {
        return;
    };
    let runs: Vec<(&str, bool)> = [
        "leaf",
        "through",
        "select_only",
        "outside",
        "pointer",
        "branch",
        "popcount",
        "spin",
        "ping",
        "pong",
        "missing",
        "sink",
    ]
    .into_iter()
    .map(|name| (name, module.runs_without_waiting(name)))
    .collect();
    assert_eq!(
        runs,
        vec![
            // A body of its own, and one that only calls such bodies.
            ("leaf", true),
            ("through", true),
            // The compiler turned the comparison into a select: still straight-line.
            ("select_only", true),
            // Calls a function the module only declares, or one behind a pointer.
            ("outside", false),
            ("pointer", false),
            // A loop that waits on a flag another thread sets, an intrinsic, and assembly (a syscall is one).
            ("branch", false),
            ("popcount", false),
            ("spin", false),
            // Each can reach itself, which `-O1` leaves as a call cycle.
            ("ping", false),
            ("pong", false),
            // Not defined here at all.
            ("missing", false),
            ("sink", false),
        ]
    );
}

fn helpers<'a>(names: &[&'a str]) -> Vec<Helper<'a>> {
    names.iter().map(|name| Helper::named(name)).collect()
}

/// Bitcode of `source` for the host, or `None` when the C compiler cannot write it. The source
/// stays in the scratch directory as `module.c`.
fn bitcode_of(compiler: &str, scratch: &Scratch, source: &str) -> Option<Module> {
    let path = scratch.0.join("module.c");
    std::fs::write(&path, source).unwrap();
    let bitcode = scratch.0.join("module.bc");
    let made = std::process::Command::new(compiler)
        .args(["-O1", "-ffp-contract=off", "-c", "-emit-llvm", "-o"])
        .arg(&bitcode)
        .arg(&path)
        .output()
        .expect("run the C compiler");
    made.status
        .success()
        .then(|| Module::parse(&std::fs::read(&bitcode).unwrap()).expect("decode the module"))
}

/// Helpers that compute: every integer operation, the casts between widths, comparisons, select,
/// loads and stores through computed and struct addresses, and floating-point arithmetic. Each
/// takes its inputs as arguments, so the C compiler cannot fold it away.
const COMPUTING: &str = "\
struct S { char c; long l; int i; short s; };
int w_arith(int a, int b) { return (a * b + a - b) ^ ((a | b) & (a << 3)); }
int w_div(int a, int b) { return a / b + a % b; }
unsigned w_udiv(unsigned a, unsigned b) { return a / b + a % b + (a >> 2) + (a >> 1); }
int w_sar(int a) { return (a >> 3) - (a >> 1); }
long w_ext(int a, unsigned b) { return (long)a + (long)b; }
int w_trunc(long a) { return (int)a; }
long w_select(int c, long a, long b) { return c ? a : b; }
int w_cmp(long a, long b) { return (a < b) + 2 * (a == b) + 4 * ((unsigned long)a > (unsigned long)b); }
long w_index(long *p, int i) { return p[i] + p[i + 1]; }
void w_store(long *p, int i, long v) { p[i] = v + p[i]; }
long w_struct(struct S *s) { return s->l + s->i + s->s + s->c; }
struct N { struct { int x, y; } i; long k; };
int w_nested(struct N *p, long i) { return p[i].i.y + p[i].i.x; }
double w_fp(double a, double b) { return a * b + a / b - a; }
int w_fcmp(double a, double b) { return (a < b) + 2 * (a == b) + 4 * (a != b) + 8 * (a >= b); }
double w_conv(int i, unsigned u, float f, long l) { return i + u + f + (double)l; }
int w_toint(double d) { return (int)d; }
unsigned long w_ptr(char *p, long off) { return (unsigned long)(p + off); }
";

const COMPUTING_MAIN: &str = "\
#include <stdio.h>
struct S { char c; long l; int i; short s; };
int w_arith(int, int);
int w_div(int, int);
unsigned w_udiv(unsigned, unsigned);
int w_sar(int);
long w_ext(int, unsigned);
int w_trunc(long);
long w_select(int, long, long);
int w_cmp(long, long);
long w_index(long *, int);
void w_store(long *, int, long);
long w_struct(struct S *);
struct N { struct { int x, y; } i; long k; };
int w_nested(struct N *, long);
double w_fp(double, double);
int w_fcmp(double, double);
double w_conv(int, unsigned, float, long);
int w_toint(double);
unsigned long w_ptr(char *, long);
int main(void) {
    int ints[] = {0, 1, -1, 7, -9, 123456, -2147483647 - 1, 2147483647};
    long longs[] = {0, 1, -1, 4294967296L, -4294967297L, 9223372036854775807L};
    for (int x = 0; x < 8; x++) {
        for (int y = 0; y < 8; y++) {
            int a = ints[x], b = ints[y];
            printf(\"%d %d %u %d %ld %d\\n\", w_arith(a, b), (b != 0 && !(a == -2147483647 - 1 && b == -1)) ? w_div(a, b) : 0,
                   b != 0 ? w_udiv((unsigned)a, (unsigned)b) : 0u, w_sar(a), w_ext(a, (unsigned)b), w_trunc((long)a * b));
        }
    }
    for (int x = 0; x < 6; x++) {
        for (int y = 0; y < 6; y++) {
            printf(\"%ld %d %ld\\n\", w_select(x & 1, longs[x], longs[y]), w_cmp(longs[x], longs[y]), (long)w_trunc(longs[x] + y));
        }
    }
    long cells[6] = {10, 20, 30, 40, 50, 60};
    w_store(cells, 2, 5);
    printf(\"%ld %ld %ld\\n\", w_index(cells, 1), w_index(cells, 2), cells[2]);
    struct S s = {-3, 1000000000000L, -77, 12345};
    printf(\"%ld\\n\", w_struct(&s));
    struct N nested[2] = {{{1, 2}, 3}, {{40, 50}, 6}};
    printf(\"%d %d\\n\", w_nested(nested, 0), w_nested(nested, 1));
    double ds[] = {0.0, 1.5, -2.25, 1e10, 3.0};
    for (int x = 0; x < 5; x++) {
        for (int y = 0; y < 5; y++) {
            printf(\"%.6f %d\\n\", w_fp(ds[x], ds[y] + 0.5), w_fcmp(ds[x], ds[y]));
        }
    }
    printf(\"%d\\n\", w_fcmp(__builtin_nan(\"\"), 1.0));
    printf(\"%.4f %d %d\\n\", w_conv(-5, 4000000000u, 2.5f, -9000000000L), w_toint(-7.9), w_toint(123456.75));
    char buffer[8];
    printf(\"%d\\n\", w_ptr(buffer, 5) - w_ptr(buffer, 0) == 5);
    return 0;
}
";

#[test]
fn translated_computing_helpers_behave_as_the_c_compilers_own() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(&compiler, &scratch, COMPUTING) else {
        return;
    };
    let names = [
        "w_arith", "w_div", "w_udiv", "w_sar", "w_ext", "w_trunc", "w_select", "w_cmp", "w_index",
        "w_store", "w_struct", "w_nested", "w_fp", "w_fcmp", "w_conv", "w_toint", "w_ptr",
    ];
    let object = translate(&module, &helpers(&names), target).expect("translate the helpers");
    let main = scratch.0.join("main.c");
    std::fs::write(&main, COMPUTING_MAIN).unwrap();
    let translated = scratch.0.join("translated.o");
    std::fs::write(&translated, object).unwrap();
    let source = scratch.0.join("module.c");
    let from_c = run(&compiler, &[&source, &main], &scratch.0.join("from_c"));
    let from_bitcode = run(
        &compiler,
        &[&translated, &main],
        &scratch.0.join("from_bitcode"),
    );
    assert!(from_c.lines().count() > 100, "{from_c}");
    assert_eq!(from_bitcode, from_c);
}

#[test]
fn two_names_for_one_helper_both_link() {
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "extern int bump(int);\nstatic int shared(int a) { return bump(a) ; }\nint (*first)(int) = shared;\nint (*second)(int) = shared;\n",
    ) else {
        return;
    };
    let names = module
        .function_globals()
        .map(|(global, function)| (global.to_owned(), function.name.clone()))
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 2, "two globals point at the one function");
    let both = names
        .iter()
        .map(|(global, function)| Helper {
            function,
            symbol: global,
        })
        .collect::<Vec<_>>();
    let object = translate(&module, &both, target).expect("translate both names");
    let main = scratch.0.join("main.c");
    // The names are the globals': link a program that calls through each.
    let main_source = format!(
        "#include <stdio.h>\nint bump(int a) {{ return a + 1; }}\nextern int {first}(int);\nextern int {second}(int);\nint main(void) {{ printf(\"%d %d\\n\", {first}(1), {second}(10)); return 0; }}\n",
        first = names[0].0,
        second = names[1].0
    );
    std::fs::write(&main, main_source).unwrap();
    let translated = scratch.0.join("translated.o");
    std::fs::write(&translated, object).unwrap();
    assert_eq!(
        run(&compiler, &[&translated, &main], &scratch.0.join("out")),
        "2 11\n"
    );
}

/// The machine instructions glibc and the C library headers reach for through inline assembly,
/// written as the C library headers write them: `htonl`, `htons`, `isnan`/`isinf` on a `double`
/// and on a `float`, and `FD_ZERO`.
const ASSEMBLY: &str = "\
unsigned a_bswap32(unsigned v) { __asm__(\"bswap %0\" : \"=r\"(v) : \"0\"(v)); return v; }
unsigned a_bswap16(unsigned v) {
    unsigned short s = (unsigned short)v;
    __asm__(\"rorw $8, %w0\" : \"=r\"(s) : \"0\"(s) : \"cc\");
    return s;
}
int a_mask_double(double d) { int m; __asm__(\"pmovmskb %1, %0\" : \"=r\"(m) : \"x\"(d)); return m & 0xff; }
long a_mask_wide(double d) { long m; __asm__(\"pmovmskb %1, %0\" : \"=r\"(m) : \"x\"(d)); return m & 0xff; }
int a_mask_float(float f) { int m; __asm__(\"pmovmskb %1, %0\" : \"=r\"(m) : \"x\"(f)); return m & 0xf; }
void a_zero(unsigned long *set) {
    long count = 16;
    __asm__ volatile(\"cld; rep; stosq\" : \"=c\"(count), \"=D\"(set) : \"a\"(0), \"0\"(count), \"1\"(set) : \"memory\");
}
";

const ASSEMBLY_MAIN: &str = "\
#include <stdio.h>
unsigned a_bswap32(unsigned);
unsigned a_bswap16(unsigned);
int a_mask_double(double);
long a_mask_wide(double);
int a_mask_float(float);
void a_zero(unsigned long *);
int main(void) {
    unsigned words[] = {0u, 1u, 0x12345678u, 0xffffffffu, 0x80000000u, 0x0000ff00u};
    for (int i = 0; i < 6; i++) printf(\"%08x %04x\\n\", a_bswap32(words[i]), a_bswap16(words[i]));
    double doubles[] = {0.0, -0.0, 1.5, -2.25, __builtin_nan(\"\"), __builtin_inf(), -__builtin_inf(), 1e308 * 10};
    for (int i = 0; i < 8; i++) printf(\"%d %ld\\n\", a_mask_double(doubles[i]), a_mask_wide(doubles[i]));
    float floats[] = {0.0f, -0.0f, 1.5f, -2.25f, __builtin_nanf(\"\"), __builtin_inff(), -__builtin_inff()};
    for (int i = 0; i < 7; i++) printf(\"%d\\n\", a_mask_float(floats[i]));
    unsigned long set[17];
    for (int i = 0; i < 17; i++) set[i] = 0xa5a5a5a5a5a5a5a5ul + i;
    a_zero(set);
    for (int i = 0; i < 17; i++) printf(\"%lx\\n\", set[i]);
    return 0;
}
";

#[test]
fn translated_inline_assembly_behaves_as_the_machine_instructions_do() {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(&compiler, &scratch, ASSEMBLY) else {
        return;
    };
    let names = [
        "a_bswap32",
        "a_bswap16",
        "a_mask_double",
        "a_mask_wide",
        "a_mask_float",
        "a_zero",
    ];
    let object = translate(&module, &helpers(&names), target).expect("translate the helpers");
    let main = scratch.0.join("main.c");
    std::fs::write(&main, ASSEMBLY_MAIN).unwrap();
    let translated = scratch.0.join("translated.o");
    std::fs::write(&translated, object).unwrap();
    let source = scratch.0.join("module.c");
    let from_c = run(&compiler, &[&source, &main], &scratch.0.join("from_c"));
    let from_bitcode = run(
        &compiler,
        &[&translated, &main],
        &scratch.0.join("from_bitcode"),
    );
    assert_eq!(from_c.lines().count(), 6 + 8 + 7 + 17, "{from_c}");
    assert_eq!(from_bitcode, from_c);
}

#[test]
fn assembly_outside_the_templates_is_an_error_that_quotes_it() {
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(
        &compiler,
        &scratch,
        "unsigned other(unsigned v) { __asm__(\"bswap %0\" : \"=r\"(v) : \"0\"(v)); return v; }\n\
         unsigned unlisted(unsigned v) { __asm__(\"not %0\" : \"=r\"(v) : \"0\"(v)); return v; }\n",
    ) else {
        return;
    };
    let error = translate(&module, &helpers(&["unlisted"]), target).unwrap_err();
    assert_eq!(
        error.to_string(),
        "cannot translate the C helper `unlisted`: it contains inline assembly `not $0` with constraints `=r,0,~{dirflag},~{fpsr},~{flags}`, which is not supported"
    );
}

/// Helpers whose volatile accesses an optimizer would otherwise merge, drop or forward.
const VOLATILE: &str = "\
int read_twice(volatile int *p) { int a = *p; return a + *p; }
void write_twice(volatile int *p) { *p = 1; *p = 2; }
int write_then_read(volatile int *p) { *p = 5; return *p; }
void read_and_discard(volatile int *p) { (void)*p; }
";

/// Counts the instructions that touch one page: the page faults on each, the handler opens it and
/// single-steps, and the trap after the instruction closes it again.
const ACCESS_COUNTER: &str = "\
#define _GNU_SOURCE
#include <signal.h>
#include <stdio.h>
#include <sys/mman.h>
#include <ucontext.h>
int read_twice(volatile int *);
void write_twice(volatile int *);
int write_then_read(volatile int *);
void read_and_discard(volatile int *);
static int *page;
static volatile int accesses;
static void fault(int signal, siginfo_t *info, void *context) {
    accesses++;
    mprotect(page, 4096, PROT_READ | PROT_WRITE);
    ((ucontext_t *)context)->uc_mcontext.gregs[REG_EFL] |= 0x100;
}
static void step(int signal, siginfo_t *info, void *context) {
    mprotect(page, 4096, PROT_NONE);
    ((ucontext_t *)context)->uc_mcontext.gregs[REG_EFL] &= ~0x100;
}
static void handle(int number, void (*handler)(int, siginfo_t *, void *)) {
    struct sigaction action = {0};
    action.sa_sigaction = handler;
    action.sa_flags = SA_SIGINFO;
    sigaction(number, &action, 0);
}
static void report(const char *name, int value) {
    printf(\"%s %d %d\\n\", name, value, accesses);
    accesses = 0;
}
int main(void) {
    page = mmap(0, 4096, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    handle(SIGSEGV, fault);
    handle(SIGTRAP, step);
    report(\"read_twice\", read_twice(page));
    write_twice(page);
    report(\"write_twice\", 0);
    report(\"write_then_read\", write_then_read(page));
    read_and_discard(page);
    report(\"read_and_discard\", 0);
    return 0;
}
";

#[test]
fn a_volatile_access_in_a_helper_happens_as_often_as_it_is_written() {
    // The counter single-steps through the x86 trap flag.
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return;
    }
    let Some(compiler) = c_compiler() else {
        return;
    };
    let Some(target) = NativeTarget::host() else {
        return;
    };
    let scratch = Scratch::new();
    let Some(module) = bitcode_of(&compiler, &scratch, VOLATILE) else {
        return;
    };
    let object = translate(
        &module,
        &helpers(&[
            "read_twice",
            "write_twice",
            "write_then_read",
            "read_and_discard",
        ]),
        target,
    )
    .expect("translate the volatile helpers");
    let translated = scratch.0.join("translated.o");
    std::fs::write(&translated, object).unwrap();
    let main = scratch.0.join("counter.c");
    std::fs::write(&main, ACCESS_COUNTER).unwrap();
    assert_eq!(
        run(&compiler, &[&translated, &main], &scratch.0.join("counter")),
        "read_twice 0 2\nwrite_twice 0 2\nwrite_then_read 5 2\nread_and_discard 0 1\n"
    );
}
