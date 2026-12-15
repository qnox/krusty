//! The host boundary: the one place `wasm-js` and `wasm-wasi` differ.
//!
//! A module reaches the outside world only through what it imports. Both hosts are given the same
//! narrow surface — "these bytes of linear memory are output" — so the runtime above this file is
//! written once. The JavaScript host also captures frames for Throwable instances. Under `wasm-js` that is one function the loader supplies; under `wasm-wasi` it is
//! WASI's own `fd_write`, wrapped so its iovec bookkeeping stays here.
//!
//! The JavaScript loader is an artifact of the compilation, as kotlinc's `<module>.mjs` is: it
//! instantiates the module and runs its entry, so `node <module>.mjs` runs the program under either
//! target.

use super::encode::{Code, Function, FunctionImport, Module, ValType};
use super::js_code::JsFunctions;
use super::runtime::BUFFER;
use super::target::WasmTarget;

/// What the host supplies to the runtime.
pub(super) struct Host {
    /// `(length: i32) -> ()`: write `length` bytes staged at [`BUFFER`] to standard output.
    pub(super) flush: u32,
    pub(super) capture_stack: Option<u32>,
    target: WasmTarget,
    /// The imported function output goes through: the loader's `write(pointer, length)` under
    /// `wasm-js`, WASI's `fd_write` under `wasm-wasi`.
    import: u32,
}

impl Host {
    /// The target this host runs a module on.
    pub(super) fn target(&self) -> WasmTarget {
        self.target
    }

    /// Declare the target's imports. Runs before any function is defined.
    pub(super) fn import(module: &mut Module, target: WasmTarget, string: u32) -> Self {
        module.memory(1);
        match target {
            WasmTarget::Js => {
                let ty = module.func_type(vec![ValType::I32, ValType::I32], Vec::new());
                let write = module.import(FunctionImport {
                    module: "krusty".to_string(),
                    name: "write".to_string(),
                    ty,
                });
                let ty = module.func_type(Vec::new(), vec![ValType::reference(string)]);
                let capture_stack = module.import(FunctionImport {
                    module: "krusty".to_string(),
                    name: "captureStack".to_string(),
                    ty,
                });
                Self {
                    capture_stack: Some(capture_stack),
                    // Declared now, defined by `declare` once the imports are complete.
                    flush: u32::MAX,
                    target,
                    import: write,
                }
            }
            WasmTarget::Wasi => {
                let ty = module.func_type(vec![ValType::I32; 4], vec![ValType::I32]);
                let fd_write = module.import(FunctionImport {
                    module: "wasi_snapshot_preview1".to_string(),
                    name: "fd_write".to_string(),
                    ty,
                });
                Self {
                    flush: u32::MAX,
                    target,
                    import: fd_write,
                    capture_stack: None,
                }
            }
        }
    }

    /// Define `flush` over the target's import. Runs after every import is declared.
    pub(super) fn declare(&mut self, module: &mut Module, strings: (u32, u32)) {
        self.flush = module.declare();
        let ty = module.func_type(vec![ValType::I32], Vec::new());
        let mut code = Code::default();
        match self.target {
            WasmTarget::Js => {
                code.i32_const(BUFFER).local_get(0).call(self.import);
                define_string_writer(module, strings);
            }
            WasmTarget::Wasi => {
                // iovec { base: BUFFER, length } at address 0, one of them, to fd 1; the count
                // written goes to address 8. Standard output takes the whole buffer from the hosts
                // krusty runs under; a short write would need a loop here.
                code.i32_const(0).i32_const(BUFFER).i32_store(0);
                code.i32_const(0).local_get(0).i32_store(4);
                code.i32_const(1)
                    .i32_const(0)
                    .i32_const(1)
                    .i32_const(8)
                    .call(self.import)
                    .drop_();
            }
        }
        module.define(
            self.flush,
            Function {
                ty,
                locals: Vec::new(),
                code,
            },
        );
    }

    /// The JavaScript loader that runs `<module_name>.wasm` under this target with Node.js.
    pub(super) fn loader(&self, module_name: &str, js: &JsFunctions) -> String {
        let fs = js.module_binding("$krustyFs");
        let globals = js.module_binding("$krustyGlobals");
        let import_fs = format!("import {fs} from 'node:fs';\n");
        let read = format!(
            "const bytes = {fs}.readFileSync(new URL('./{module_name}.wasm', import.meta.url));\n\
             const module = new WebAssembly.Module(bytes);\n"
        );
        match self.target {
            // `console.log` queues its output on a piped stdout, so the module's own writes join
            // the same stream rather than overtaking it with a synchronous write.
            WasmTarget::Js => format!(
                "{import_fs}{}{{\n{read}let memory;\nlet exports;\n{CAPTURE_STACK}\n{}\
                 const imports = {{\n  krusty: {{\n    write: (pointer, length) => {{\n      \
                 process.stdout.write(new Uint8Array(memory.buffer, pointer, length).slice());\n    }},\n    captureStack,\n  }},\n{}}};\n\
                 const instance = new WebAssembly.Instance(module, imports);\n\
                 exports = instance.exports;\n\
                 memory = exports.memory;\n\
                 exports._start();\n}}\n",
                js.loader_globals(&globals),
                js.loader_imports("exports", &globals),
                if js.is_empty() { "" } else { "  js_code,\n" },
            ),
            WasmTarget::Wasi => format!(
                "{import_fs}import {{ WASI }} from 'node:wasi';\n{read}\
                 const wasi = new WASI({{ version: 'preview1', args: process.argv.slice(1), env: process.env }});\n\
                 const instance = new WebAssembly.Instance(module, wasi.getImportObject());\n\
                 wasi.start(instance);\n"
            ),
        }
    }
}

/// The browser supplies the module bytes and receives decoded stdout.
pub(super) fn browser_loader(js: &JsFunctions) -> String {
    let globals = js.module_binding("$krustyGlobals");
    format!(
        "export async function run(bytes, write) {{
\
         let memory;
let exports;
const console = Object.create(globalThis.console);
console.log = (...values) => write(values.map(String).join(' ') + '\\n');
{CAPTURE_STACK}
{}{}\
         const decoder = new TextDecoder();
\
         const imports = {{ krusty: {{ write: (pointer, length) => {{
\
           const bytes = new Uint8Array(memory.buffer, pointer, length);
\
           write(decoder.decode(bytes, {{ stream: true }}));
\
         }}, captureStack }}, {} }};
\
         const {{ instance }} = await WebAssembly.instantiate(bytes, imports);
\
         exports = instance.exports;
\
         memory = exports.memory;
\
         exports._start();
\
         write(decoder.decode());
\
         }}
",
        js.loader_globals(&globals),
        js.loader_imports("exports", &globals),
        if js.is_empty() { "" } else { "js_code" },
    )
}

// The Error belongs to the constructor's call stack. The Kotlin library prints Throwable's own
// header, so transfer only the frames. UTF-16 code units preserve the host's text as a Kotlin String.
const CAPTURE_STACK: &str = r#"
function captureStack() {
  const error = new Error();
  if (typeof Error.captureStackTrace === 'function') Error.captureStackTrace(error, captureStack);
  const frames = typeof error.stack === 'string'
    ? error.stack.replace(/^Error(?:\r?\n|$)/, '').replace(/^captureStack@[^\n]*\n/, '')
    : '';
  const text = exports.krusty_new_stack_string(frames.length);
  for (let index = 0; index < frames.length; index++) {
    exports.krusty_set_stack_string_unit(text, index, frames.charCodeAt(index));
  }
  return text;
}
"#;

pub(super) const NEW_STRING: &str = "krusty_new_stack_string";
pub(super) const SET_STRING_UNIT: &str = "krusty_set_stack_string_unit";

fn define_string_writer(module: &mut Module, (chars, string): (u32, u32)) {
    let allocate = module.declare();
    let ty = module.func_type(vec![ValType::I32], vec![ValType::reference(string)]);
    let mut code = Code::default();
    code.local_get(0)
        .array_new_default(chars)
        .struct_new(string);
    module.define(
        allocate,
        Function {
            ty,
            locals: Vec::new(),
            code,
        },
    );
    module.export_function(NEW_STRING, allocate);

    let set = module.declare();
    let ty = module.func_type(
        vec![ValType::reference(string), ValType::I32, ValType::I32],
        Vec::new(),
    );
    let mut code = Code::default();
    code.local_get(0)
        .struct_get(string, 0)
        .local_get(1)
        .local_get(2)
        .array_set(chars);
    module.define(
        set,
        Function {
            ty,
            locals: Vec::new(),
            code,
        },
    );
    module.export_function(SET_STRING_UNIT, set);
}
