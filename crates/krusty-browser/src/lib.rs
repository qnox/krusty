//! Browser entry point for the Kotlin/Wasm compiler and native Compose pass.

mod compilation;
mod host;

use std::cell::RefCell;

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

thread_local! {
    static STAGED: RefCell<Vec<Archive>> = const { RefCell::new(Vec::new()) };
    static OPENED: RefCell<Option<Result<KlibLibraries, String>>> = const { RefCell::new(None) };
}

/// Install the browser's archive host before any archive is read.
#[wasm_bindgen(start)]
fn start() {
    let _ = krusty::klib::archive_host::install_archive_host(&host::BrowserArchiveHost);
}

/// Stage one library for [`krusty_open`]: the platform stdlib first, then its dependencies.
#[wasm_bindgen]
pub fn stage_archive(archive: Archive) {
    STAGED.with(|staged| staged.borrow_mut().push(archive));
}

/// Open the staged libraries. Inflating and digesting suspend on the browser's own APIs, so the
/// page calls this through `WebAssembly.promising`. Returns zero on success; the failure message
/// is read with [`Compiler::opened`].
#[no_mangle]
pub extern "C" fn krusty_open() -> i32 {
    let mut staged = STAGED
        .with(|staged| std::mem::take(&mut *staged.borrow_mut()))
        .into_iter();
    let result = match staged.next() {
        Some(stdlib) => {
            compilation::open_libraries(stdlib, staged.collect()).map_err(|error| error.to_string())
        }
        None => Err("no library was staged".to_owned()),
    };
    let status = i32::from(result.is_err());
    OPENED.with(|opened| *opened.borrow_mut() = Some(result));
    status
}

#[wasm_bindgen]
pub struct Compiler {
    libraries: KlibLibraries,
}

#[wasm_bindgen]
impl Compiler {
    /// The libraries [`krusty_open`] opened.
    pub fn opened() -> Result<Compiler, JsError> {
        match OPENED.with(|opened| opened.borrow_mut().take()) {
            Some(Ok(libraries)) => Ok(Self { libraries }),
            Some(Err(message)) => Err(JsError::new(&message)),
            None => Err(JsError::new("the libraries were not opened")),
        }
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
