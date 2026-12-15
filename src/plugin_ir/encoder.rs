//! Collects the module's [`ModuleIr`] from Pass 2's checked bodies: every top-level function of
//! every Kotlin source, numbered by file and position as the plugin IR names them.

use crate::compiler::{CheckedBodyObserver, ObservedBody, ObservedModule};
use crate::diag::Span;
use crate::fir::{CallableId, DeclarationId, DeclarationKind, SourceFileId};
use crate::fx_hash::HashMap;
use krusty_plugin_api::ir::{FileIr, FunctionIr, ModuleIr};

use super::call_spans::CallSpans;
use super::function::encode_function;
use super::types::package_name;
use super::Refusal;
use crate::diag::kotlinc_offsets::{kotlinc_text, Utf16Offsets};

/// One encoded file's source identity and its top-level callable ids in declaration order.
pub(crate) struct EncodedFile {
    pub(crate) source: SourceFileId,
    pub(crate) functions: Vec<CallableId>,
}

/// The plugin [`ModuleIr`] alongside checked source/callable identities needed to apply a
/// transformed IR back.
pub(crate) struct EncodedModule {
    pub(crate) ir: ModuleIr,
    pub(crate) files: Vec<EncodedFile>,
}

pub(crate) struct ModuleIrEncoder<'p> {
    /// The path of each source input, in input order.
    paths: &'p [String],
    files: Vec<FileState>,
    /// The plugin IR's numbering of each top-level function: its file, then its position there.
    pub(super) positions: HashMap<DeclarationId, (u32, u32)>,
    refusal: Option<Refusal>,
}

struct FileState {
    source: SourceFileId,
    ir: FileIr,
    raw_text: String,
    offsets: Utf16Offsets,
    /// Each function's name, its IR once its body is checked, and its checked callable id.
    functions: Vec<(String, Option<FunctionIr>, Option<CallableId>)>,
}

impl<'p> ModuleIrEncoder<'p> {
    pub(crate) fn new(paths: &'p [String]) -> Self {
        Self {
            paths,
            files: Vec::new(),
            positions: HashMap::default(),
            refusal: None,
        }
    }

    fn refuse(&mut self, refusal: Refusal) {
        self.refusal.get_or_insert(refusal);
    }

    /// The module's IR, or why the plugin IR cannot spell it: the first refusal in Pass 2's order,
    /// or a function whose body never reached Pass 2 as an ordinary body.
    pub(super) fn finish(self) -> Result<ModuleIr, Refusal> {
        self.finish_encoded().map(|encoded| encoded.ir)
    }

    /// The module's IR paired with its checked module metadata, or why the plugin IR cannot spell it.
    pub(crate) fn finish_encoded(self) -> Result<EncodedModule, Refusal> {
        if let Some(refusal) = self.refusal {
            return Err(refusal);
        }
        let mut ir_files = Vec::with_capacity(self.files.len());
        let mut meta_files = Vec::with_capacity(self.files.len());
        for file in self.files {
            let mut functions = Vec::with_capacity(file.functions.len());
            let mut callable_ids = Vec::with_capacity(file.functions.len());
            for (name, function, callable) in file.functions {
                let function = function.ok_or_else(|| Refusal {
                    source: file.source,
                    span: Span::new(0, 0),
                    what: format!(
                        "the function `{name}`, whose body is not checked as an ordinary body"
                    ),
                })?;
                let callable = callable.ok_or_else(|| Refusal {
                    source: file.source,
                    span: Span::new(0, 0),
                    what: format!("the function `{name}`, whose callable identity is missing"),
                })?;
                functions.push(function);
                callable_ids.push(callable);
            }
            ir_files.push(FileIr {
                functions,
                ..file.ir
            });
            meta_files.push(EncodedFile {
                source: file.source,
                functions: callable_ids,
            });
        }
        Ok(EncodedModule {
            ir: ModuleIr { files: ir_files },
            files: meta_files,
        })
    }
}

impl CheckedBodyObserver for ModuleIrEncoder<'_> {
    fn begin_module(&mut self, module: ObservedModule<'_>) {
        for source in module.sources {
            let file = self.files.len() as u32;
            let mut functions = Vec::new();
            for &declaration in module.index.source_inventory(source.id) {
                let Some(anchor) = module.index.declaration_anchor(declaration) else {
                    continue;
                };
                let name = module.index.declaration_name(declaration).unwrap_or("");
                if anchor.kind == DeclarationKind::Function && anchor.owner.is_none() {
                    self.positions
                        .insert(declaration, (file, functions.len() as u32));
                    let callable = module
                        .index
                        .callable_for_declaration(declaration)
                        .map(|header| header.id);
                    functions.push((name.to_string(), None, callable));
                } else if anchor.owner.is_none() {
                    self.refuse(Refusal {
                        source: source.id,
                        span: Span::new(0, 0),
                        what: format!("the {:?} declaration `{name}`", anchor.kind),
                    });
                }
            }
            let package = module
                .source_map
                .get(source.id)
                .map(|file| package_name(file.package))
                .unwrap_or_default();
            self.files.push(FileState {
                source: source.id,
                ir: FileIr {
                    path: self.paths[source.id.raw() as usize].clone(),
                    package,
                    text: kotlinc_text(source.text),
                    functions: Vec::new(),
                },
                raw_text: source.text.to_string(),
                offsets: Utf16Offsets::new(source.text),
                functions,
            });
        }
    }

    fn observe(&mut self, observed: ObservedBody<'_>) {
        if self.refusal.is_some() {
            return;
        }
        let declaration = DeclarationId::from_raw(observed.owner.raw());
        let Some(&(file, position)) = self.positions.get(&declaration) else {
            let name = observed.index.declaration_name(declaration).unwrap_or("");
            self.refuse(Refusal {
                source: observed.source,
                span: Span::new(0, 0),
                what: format!("the body of `{name}`"),
            });
            return;
        };
        if observed.body.is_default_fragment() {
            let name = observed.index.declaration_name(declaration).unwrap_or("");
            self.refuse(Refusal {
                source: observed.source,
                span: Span::new(0, 0),
                what: format!("a default value of a parameter of `{name}`"),
            });
            return;
        }
        let state = &self.files[file as usize];
        // Each body's syntax is parsed for it alone.
        let calls = CallSpans::new(observed.file);
        match encode_function(
            &observed,
            declaration,
            &state.raw_text,
            &state.offsets,
            &calls,
            &self.positions,
        ) {
            Ok(function) => {
                self.files[file as usize].functions[position as usize].1 = Some(function)
            }
            Err(refusal) => self.refuse(refusal),
        }
    }
}
