//! Browser entry point for the Kotlin/Wasm compiler and native Compose pass.

mod compilation;

use krusty::klib_libraries::KlibLibraries;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Archive {
    name: String,
    bytes: Box<[u8]>,
}

#[wasm_bindgen]
impl Archive {
    #[wasm_bindgen(constructor)]
    pub fn new(name: String, bytes: Box<[u8]>) -> Self {
        Self { name, bytes }
    }
}

#[wasm_bindgen]
pub struct Compiler {
    libraries: KlibLibraries,
}

#[wasm_bindgen]
impl Compiler {
    #[wasm_bindgen(constructor)]
    pub fn new(stdlib: Archive, dependencies: Vec<Archive>) -> Result<Compiler, JsError> {
        Ok(Self {
            libraries: compilation::open_libraries(stdlib, dependencies)?,
        })
    }

    pub fn compile(&self, source: &str) -> Result<Compilation, JsError> {
        compilation::compile(&self.libraries, source).map_err(Into::into)
    }
}

#[wasm_bindgen(getter_with_clone)]
pub struct Compilation {
    pub diagnostics: String,
    pub wasm: Option<Box<[u8]>>,
    pub loader: Option<String>,
}
