//! A `.def` file and its headers to an interop library: a KLIB laid out as Kotlin/Native's
//! `cinterop -Xccall-mode direct` writes one, holding only metadata.
//!
//! The headers are read as one translation unit — an `#include` of each header the `.def` file
//! lists, then the `.def` file's own code — with its `compilerOpts` macros and include
//! directories. The declarations of the library's own headers, and everything they reference,
//! become Kotlin declarations ([`registry`], [`mirror`], then a module per kind of declaration);
//! [`emit`] writes them as package fragments, and the manifest records what the `.def` file said.
//!
//! The library depends only on the Kotlin standard library: a type from a header outside the
//! library's own is declared in the library too, as cinterop does without platform libraries.

mod callables;
mod def_exports;
mod emit;
mod enums;
mod headers;
mod kotlin_type;
mod macros;
mod mirror;
mod registry;
mod sha256;
mod spelling;
mod structs;
mod stub;
mod typedefs;

use std::collections::HashSet;
use std::path::PathBuf;

use super::compiler_headers::preprocessor_for;
use super::declarations::parse_with_macros;
use super::def_file::{CompilerOptions, DefFile};
use super::model::{Origin, Storage};
use super::preprocessor::IncludeDir;
use crate::NativeTarget;
use callables::{function_stubs, global_property, Definition};
pub(crate) use def_exports::c_compiler;
use headers::{header_id, header_name, HeaderFilter};
use krusty::klib::write::{KlibPlatform, KlibStamp, KlibWriter};
use krusty::kotlin_version::{Quirk, QuirkFixes};
use mirror::{EnumStyles, Mapper};
use registry::Registry;
use stub::Package;

/// What to build an interop library from.
pub(crate) struct InteropRequest<'a> {
    pub(crate) def: &'a DefFile,
    /// The library's `unique_name`, which its module is named after.
    pub(crate) unique_name: &'a str,
    /// The package when the `.def` file names none.
    pub(crate) default_package: &'a str,
    pub(crate) target: NativeTarget,
    /// The C library's include directories, searched after the compiler's own headers.
    pub(crate) system_dirs: Vec<IncludeDir>,
    /// The target's sysroot, below which a header is named by its path.
    pub(crate) sysroot: Option<PathBuf>,
    pub(crate) stamp: KlibStamp,
    /// Headers given beside the `.def` file (`-header`), read after its own.
    pub(crate) extra_headers: Vec<String>,
    /// Compiler options given beside the `.def` file (`-compiler-option`), after its own.
    pub(crate) extra_compiler_options: Vec<String>,
    /// The kotlinc quirks this library is built without: a fixed defect gives the behavior the
    /// language and the C library say, and an unfixed one reproduces kotlinc-native's cinterop.
    pub(crate) fixes: QuirkFixes,
    /// The libraries the `.def` file's `depends` names, which declare their own headers' types.
    pub(crate) dependencies: Vec<InteropDependency>,
    /// Whether every declaration is annotated `@ExperimentalForeignApi`. The Kotlin/Native
    /// distribution's platform libraries are made without it (`-Xdisable-experimental-annotation`).
    pub(crate) experimental_annotation: bool,
    /// What the library does with the C code of its `.def` file.
    pub(crate) def_code: DefCode,
}

/// What building a library does with the C code its `.def` file defines functions in.
#[derive(Clone, Debug)]
pub(crate) enum DefCode {
    /// Leave the code out: its functions stay declared but not callable. For a library whose
    /// functions the program reaches through another library, such as a platform library.
    Skip,
    /// Compile the code with this C compiler into machine code shipped in the library. The compiler
    /// is needed to build the library only; compiling and linking a program that uses it needs none.
    /// `None` is a build with no compiler found, an error when the code defines a function.
    Compile(Option<PathBuf>),
}

/// An interop library this one depends on: what its headers declare is referred to, not declared
/// again.
pub(crate) struct InteropDependency {
    /// The dependency's `unique_name`, recorded in this library's `depends`.
    pub(crate) unique_name: String,
    /// The dependency's package.
    pub(crate) package: String,
    /// The ids of the headers the dependency binds (`includedHeaders` of its manifest).
    pub(crate) included_headers: HashSet<String>,
}

/// Why an interop library could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CinteropError(pub(crate) String);

impl std::fmt::Display for CinteropError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CinteropError {}

/// The path the translation unit's main file is read as; the `.def` file's code is in it.
const MAIN_FILE: &str = "<def>";

/// Build the interop library `request` describes.
pub(crate) fn interop_library(request: InteropRequest<'_>) -> Result<KlibWriter, CinteropError> {
    let def = request.def;
    let Some(konan_target) = request.target.konan_name() else {
        return Err(CinteropError(format!(
            "Kotlin/Native has no interop library format for {}",
            request.target
        )));
    };
    let list = |key: &str| {
        def.list(key, "linux", konan_target)
            .map_err(|error| CinteropError(format!("{key}: {error}")))
    };
    let mut compiler_options = list("compilerOpts")?;
    compiler_options.extend(request.extra_compiler_options.iter().cloned());
    let options = CompilerOptions::parse(&compiler_options).map_err(CinteropError)?;
    let mut header_list = list("headers")?;
    header_list.extend(request.extra_headers.iter().cloned());
    let filter = HeaderFilter::new(list("headerFilter")?);
    // `excludedFunctions` drops global variables of that name as well as functions, and
    // `excludedMacros` drops macros, as Kotlin/Native's cinterop does.
    let excluded: HashSet<String> = list("excludedFunctions")?.into_iter().collect();
    let excluded_macros: HashSet<String> = list("excludedMacros")?.into_iter().collect();
    let strict = list("strictEnums")?;
    let non_strict = list("nonStrictEnums")?;
    let package = def
        .value("package", "linux", konan_target)
        .unwrap_or_else(|| request.default_package.to_string());

    let user_dirs: Vec<IncludeDir> = options
        .include_dirs
        .iter()
        .map(|dir| IncludeDir::Disk(PathBuf::from(dir)))
        .collect();
    let mut preprocessor = preprocessor_for(request.target, user_dirs, request.system_dirs.clone())
        .map_err(|error| CinteropError(error.to_string()))?;
    preprocessor
        .predefine(&options.predefines())
        .map_err(|error| CinteropError(error.to_string()))?;
    let mut main = String::new();
    for header in &header_list {
        main.push_str(&format!("#include <{header}>\n"));
    }
    main.push_str(&def.code);
    let tokens = preprocessor
        .run(MAIN_FILE, &main)
        .map_err(|error| CinteropError(error.to_string()))?;
    let dirs = preprocessor.include_dirs().to_vec();
    // The dependency whose headers include `file`, found by the manifest id of the file.
    let dependency_ids =
        std::cell::RefCell::new(std::collections::HashMap::<String, Option<usize>>::new());
    let dependency_of = |file: &str| -> Option<usize> {
        if file == MAIN_FILE || request.dependencies.is_empty() {
            return None;
        }
        *dependency_ids
            .borrow_mut()
            .entry(file.to_string())
            .or_insert_with(|| {
                let id = header_id(&dirs, request.sysroot.as_deref(), file);
                request
                    .dependencies
                    .iter()
                    .position(|dependency| dependency.included_headers.contains(&id))
            })
    };
    let own_file = |file: &str| {
        file == MAIN_FILE
            || (header_name(&dirs, file).is_some_and(|name| filter.includes(&name))
                && dependency_of(file).is_none())
    };
    let foreign_package = |origin: &Origin| {
        dependency_of(&origin.file)
            .map(|index| request.dependencies[index].package.replace('.', "/"))
    };

    // Every name an own header or the `.def` code defines a macro by, read once at the end: an
    // object-like macro as its expansion, a name `#undef` left as itself (it may now name a
    // function), a function-like macro not at all.
    let mut seen = HashSet::new();
    let mut macros = Vec::new();
    for (name, file) in preprocessor.definitions.clone() {
        if !file.as_deref().is_some_and(own_file) || !seen.insert(name.clone()) {
            continue;
        }
        if excluded_macros.contains(&*name) {
            continue;
        }
        if preprocessor
            .macros
            .get(&name)
            .is_some_and(|definition| definition.params.is_some())
        {
            continue;
        }
        let expansion = preprocessor
            .expand_name(&name)
            .map_err(|error| CinteropError(error.to_string()))?;
        macros.push((name, expansion));
    }
    let (header, constants) = parse_with_macros(&tokens, &macros, request.target)
        .map_err(|error| CinteropError(error.to_string()))?;
    let declarations = &header.declarations;
    let mut layouts = header.layouts;

    let own = |origin: &Origin| own_file(&origin.file);
    let registry = Registry::new(declarations, own);
    let mapper = Mapper::new(
        declarations,
        &registry,
        &package,
        &EnumStyles {
            strict: &strict,
            non_strict: &non_strict,
        },
        &foreign_package,
        request.experimental_annotation,
    );

    let mut contents = Package::default();
    for &id in &registry.records {
        let record = declarations.record(id);
        if record.fields.is_some() && !mapper.is_foreign(&record.origin) {
            if let Some(classes) = structs::record_classes(&mapper, &mut layouts, id) {
                contents.classes.push(classes);
            }
        }
    }
    let own_enums: Vec<_> = registry
        .enums
        .iter()
        .copied()
        .filter(|&id| !mapper.is_foreign(&declarations.enumeration(id).origin))
        .collect();
    for &id in &own_enums {
        if mapper.is_strict(id) {
            if let Ok(classes) = enums::enum_classes(&mapper, id) {
                contents.classes.push(classes);
            }
        }
    }
    for &id in &registry.typedefs {
        if declarations
            .typedef(id)
            .origin
            .as_ref()
            .is_some_and(|origin| mapper.is_foreign(origin))
        {
            continue;
        }
        contents
            .aliases
            .extend(typedefs::typedef_aliases(&mapper, id).unwrap_or_default());
    }
    for &id in &own_enums {
        contents
            .aliases
            .extend(enums::enum_aliases(&mapper, id).unwrap_or_default());
    }
    let def_functions: Vec<&str> = registry
        .functions
        .iter()
        .map(|&index| &declarations.functions[index])
        .filter(|function| {
            function.has_body
                && &*function.origin.file == MAIN_FILE
                && !excluded.contains(&*function.name)
        })
        .map(|function| &*function.name)
        .collect();
    let def_archive = match (&request.def_code, def_functions.is_empty()) {
        (DefCode::Skip, _) | (_, true) => None,
        (DefCode::Compile(None), false) => {
            return Err(CinteropError(format!(
                "the .def file defines functions in C ({}), and building the library needs a C \
                 compiler: install clang (or gcc, for the host's own target) or set \
                 KRUSTY_CINTEROP_CC. A program that uses the built library needs none",
                def_functions.join(", ")
            )));
        }
        (DefCode::Compile(Some(compiler)), false) => Some(def_exports::compile(
            &def_exports::Section {
                compiler,
                target: request.target,
                include_dirs: options.include_dirs.iter().map(PathBuf::from).collect(),
                system_dirs: request
                    .system_dirs
                    .iter()
                    .filter_map(|dir| match dir {
                        IncludeDir::Disk(path) => Some(path.clone()),
                        _ => None,
                    })
                    .collect(),
                macros: options.macros.clone(),
                library: request.unique_name,
                headers: &header_list,
                code: &def.code,
            },
            &def_functions,
        )?),
    };
    for &index in &registry.functions {
        let function = &declarations.functions[index];
        if excluded.contains(&*function.name) {
            continue;
        }
        // A body in a header leaves a function without a symbol only when its linkage is internal.
        // An `extern` one (glibc's `extern inline` of `stat`) is still defined by the C library the
        // program links. `cinterop -Xccall-mode direct` marks it uncallable all the same.
        let definition = match function.has_body {
            false => None,
            true if &*function.origin.file == MAIN_FILE => Some(Definition::DefFile),
            true if function.storage == Storage::Extern
                && request.fixes.fixes(
                    Quirk::NativeCinteropDirectModeLeavesAnExternInlineFunctionUncallable,
                ) =>
            {
                None
            }
            true => Some(Definition::Header),
        };
        if let Ok(stubs) = function_stubs(
            &mapper,
            function,
            definition,
            def_archive.is_some().then_some(request.unique_name),
        ) {
            contents.functions.extend(stubs);
        }
    }
    let mut globals: Vec<_> = registry
        .variables
        .iter()
        .map(|&index| &declarations.variables[index])
        .collect();
    globals.sort_by(|left, right| left.name.cmp(&right.name));
    // A property takes a trailing `_` while its name is a top-level class's or another property's:
    // a global variable beside a struct or enum of that name, and a macro beside either. A global
    // that was renamed keeps its new name, so a later global spelled like it takes one more `_`.
    let class_names: HashSet<&'static str> = contents
        .classes
        .iter()
        .filter_map(|classes| classes.first())
        .map(|class| class.name.segment_ref())
        .collect();
    let mut property_names: HashSet<String> = HashSet::new();
    for variable in globals {
        if excluded.contains(&*variable.name) {
            continue;
        }
        if let Ok(mut property) = global_property(&mapper, variable) {
            while class_names.contains(property.name.as_str())
                || property_names.contains(property.name.as_str())
            {
                property.name.push('_');
            }
            property_names.insert(property.name.clone());
            contents.properties.push(property);
        }
    }
    let mut macro_names: HashSet<String> = HashSet::new();
    for mut property in macros::macro_properties(&mapper, &constants) {
        while property_names.contains(property.name.as_str())
            || class_names.contains(property.name.as_str())
        {
            property.name.push('_');
        }
        macro_names.insert(property.name.clone());
        contents.properties.push(property);
    }
    // An enumerator a macro also names (glibc's `# define DT_DIR DT_DIR`) is that macro's
    // property: Kotlin/Native keeps the macro and drops the enumerator, whatever the macro's value.
    for &id in &own_enums {
        contents.properties.extend(
            enums::enum_constants(&mapper, id)
                .into_iter()
                .filter(|property| !macro_names.contains(property.name.as_str())),
        );
    }

    let mut writer = KlibWriter::new(request.unique_name, request.stamp, KlibPlatform::Native);
    let segments: Vec<&str> = package.split('.').collect();
    for depth in 1..segments.len() {
        let parent = segments[..depth].join(".");
        writer.add_empty_package(&parent, emit::empty_fragment(&parent));
    }
    for fragment in emit::fragments(&package, &contents) {
        writer.add_fragment(&package, fragment);
    }

    for (key, value) in def.properties() {
        if key != "depends" {
            writer.set_property(key, value);
        }
    }
    let forward: Vec<String> = registry
        .records
        .iter()
        .filter(|&&id| {
            let record = declarations.record(id);
            record.fields.is_none() && !mapper.is_foreign(&record.origin)
        })
        .map(|&id| format!("cnames.structs.{}", registry.record_name(id)))
        .collect();
    let mut included: Vec<String> = preprocessor
        .included
        .iter()
        .filter(|file| &***file != MAIN_FILE && own_file(file))
        .map(|file| header_id(&dirs, request.sysroot.as_deref(), file))
        .collect();
    // The builtin headers belong to the first library that binds them.
    if !filter.is_filtered()
        && !request
            .dependencies
            .iter()
            .any(|dependency| dependency.included_headers.contains("builtins"))
    {
        included.push("builtins".to_string());
    }
    let mut depends: Vec<&str> = request
        .dependencies
        .iter()
        .map(|dependency| dependency.unique_name.as_str())
        .collect();
    depends.push("stdlib");
    writer.set_property("depends", &depends.join(" "));
    writer.set_property("exportForwardDeclarations", &forward.join(" "));
    writer.set_property("includedForwardDeclarations", &forward.join(" "));
    writer.set_property("includedHeaders", &included.join(" "));
    writer.set_property("interop", "true");
    writer.set_property("ir_provider", "kotlin.native.cinterop");
    writer.set_property("native_targets", konan_target);
    writer.set_property("package", &package);
    writer.add_directory("default/resources");
    writer.add_directory(&format!("default/targets/{konan_target}/included"));
    if let Some(archive) = def_archive {
        writer.add_file(
            &format!(
                "default/targets/{konan_target}/included/{}.a",
                request.unique_name
            ),
            archive,
        );
    }
    writer.add_directory(&format!("default/targets/{konan_target}/native"));
    Ok(writer)
}

#[cfg(test)]
mod tests;
