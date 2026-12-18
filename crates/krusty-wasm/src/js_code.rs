//! JavaScript functions a `wasm-js` module imports.
//!
//! The wasm-js stdlib writes host access as a function whose whole body is a `js("…")` call, as
//! `printlnImpl(message: String?): Unit = js("console.log(message)")` does. kotlinc's
//! `JsCodeCallsLowering` turns such a function into a JavaScript function the host supplies: its
//! parameters keep their source names, so the code reads them, and a body that returns the call
//! is an expression (`(message) => console.log(message)`) where a body that only makes it is a
//! block (`(message) => { … }`). krusty imports each one from the loader under `js_code`.
//!
//! A value crosses into JavaScript as kotlinc's interop adapters pass it: a number as a number,
//! and a `String` as a JavaScript string the loader reads out of the module through two exported
//! functions.

use super::encode::{Code, Function, FunctionImport, Module, ValType};
use super::host::{NEW_STRING, SET_STRING_UNIT};
use krusty::types::Ty;

/// The import module the loader's JavaScript functions are supplied under.
const IMPORT_MODULE: &str = "js_code";

/// How a parameter of a JavaScript function crosses from the module into JavaScript.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Crossing {
    /// A number, which the JavaScript API converts itself.
    Number,
    /// A Kotlin `Boolean` is carried in Wasm as i32.
    Boolean,
    /// A `String` (or `null`), which the loader turns into a JavaScript string.
    String,
    /// A `UInt`, carried as a signed i32, which JavaScript reads as its unsigned value.
    UnsignedInt,
    /// A `ULong`, carried as a signed i64, which JavaScript reads as its unsigned `BigInt`.
    UnsignedLong,
    /// The Wasm adapter has unwrapped the opaque host value.
    Reference,
    /// A Kotlin function value, which the loader wraps as a JavaScript function calling it
    /// through the module's export.
    Closure(Closure),
    /// A nullable scalar, passed as two parameters: whether it is `null`, then its value.
    Nullable(Scalar),
}

/// A scalar, and how its carrier converts to and from the JavaScript value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Scalar {
    /// A number the JavaScript API converts itself.
    Number,
    /// A signed 64-bit integer, which is a `BigInt`.
    Wide,
    Boolean,
    UnsignedInt,
    UnsignedLong,
}

impl Scalar {
    /// The JavaScript value of the carrier `value`.
    fn js_value(self, value: &str) -> String {
        match self {
            Self::Number | Self::Wide => value.to_owned(),
            Self::Boolean => format!("Boolean({value})"),
            Self::UnsignedInt => format!("({value} >>> 0)"),
            Self::UnsignedLong => format!("BigInt.asUintN(64, {value})"),
        }
    }

    /// The carrier of the JavaScript value `value`.
    fn kotlin_value(self, value: &str) -> String {
        match self {
            Self::Boolean => format!("({value} ? 1 : 0)"),
            _ => value.to_owned(),
        }
    }

    /// The carrier's zero, which a `null` is paired with.
    fn zero(self) -> &'static str {
        match self {
            Self::Wide | Self::UnsignedLong => "0n",
            _ => "0",
        }
    }
}

/// How a value crosses between a Kotlin function value and the JavaScript function that wraps it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum CallbackValue {
    Number,
    UnsignedInt,
    UnsignedLong,
    Boolean,
    String {
        nullable: bool,
    },
    Unit,
    /// A nullable scalar, which crosses as whether it is `null` and its value.
    Nullable(Scalar),
    /// A JavaScript reference, which the loader wraps as the module's opaque host value.
    Reference {
        nullable: bool,
    },
    /// A JavaScript function the callback receives, which the module's export `adapter` makes a
    /// Kotlin function value of.
    JsFunction {
        adapter: String,
        nullable: bool,
    },
    /// A Kotlin function value the callback answers, which the loader wraps as a JavaScript
    /// function.
    KotlinFunction(Box<Closure>),
}

/// The module's export that calls a Kotlin function value, and how the wrapper converts the
/// JavaScript arguments it receives and the value the export answers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Closure {
    pub(super) export: String,
    pub(super) nullable: bool,
    pub(super) parameters: Vec<CallbackValue>,
    pub(super) result: CallbackValue,
}

impl Closure {
    fn wrapper(&self, exports: &str, value: &str) -> String {
        let to_kotlin = self
            .parameters
            .iter()
            .enumerate()
            .map(|(index, parameter)| {
                let argument = format!("args[{index}]");
                match parameter {
                    CallbackValue::Number
                    | CallbackValue::UnsignedInt
                    | CallbackValue::UnsignedLong
                    | CallbackValue::Unit => argument,
                    CallbackValue::Boolean => format!("({argument} ? 1 : 0)"),
                    CallbackValue::String { nullable } => {
                        format!("kotlinStringFromJs({argument}, {nullable})")
                    }
                    CallbackValue::Reference { nullable } => {
                        format!("kotlinJsReference({argument}, {nullable})")
                    }
                    CallbackValue::JsFunction { adapter, nullable } => format!(
                        "kotlinJsFunction({argument}, {nullable}, '{adapter}', {exports}.{adapter})"
                    ),
                    CallbackValue::KotlinFunction(_) => {
                        unreachable!("a function component answers; it is not an argument")
                    }
                    CallbackValue::Nullable(scalar) => format!(
                        "({argument} === null ? 1 : 0), ({argument} === null ? {} : {})",
                        scalar.zero(),
                        scalar.kotlin_value(&argument)
                    ),
                }
            })
            .collect::<Vec<_>>();
        let call = format!(
            "{exports}.{}({})",
            self.export,
            std::iter::once(value.to_owned())
                .chain(to_kotlin)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let wrapper = match &self.result {
            CallbackValue::Number | CallbackValue::Reference { .. } => {
                format!("(...args) => {call}")
            }
            CallbackValue::JsFunction { .. } => {
                unreachable!("a JavaScript function is an argument, not an answer")
            }
            CallbackValue::KotlinFunction(closure) => {
                format!(
                    "(...args) => ((nested) => {})({call})",
                    closure.wrapper(exports, "nested")
                )
            }
            CallbackValue::UnsignedInt => format!("(...args) => {call} >>> 0"),
            CallbackValue::UnsignedLong => format!("(...args) => BigInt.asUintN(64, {call})"),
            CallbackValue::Boolean => format!("(...args) => Boolean({call})"),
            CallbackValue::String { .. } => format!("(...args) => kotlinString({call})"),
            CallbackValue::Unit => format!("(...args) => {{ {call}; }}"),
            CallbackValue::Nullable(scalar) => format!(
                "(...args) => {{ const result = {call}; return result[0] ? null : {}; }}",
                scalar.js_value("result[1]")
            ),
        };
        let cached = format!(
            "kotlinFunction({value}, '{}', () => {wrapper})",
            self.export
        );
        if self.nullable {
            format!("({value} === null ? null : {cached})")
        } else {
            cached
        }
    }

    /// Whether a value of this function, or of a function it answers, is one `found` accepts.
    fn has(&self, found: fn(&CallbackValue) -> bool) -> bool {
        self.parameters.iter().chain([&self.result]).any(|value| {
            found(value)
                || matches!(value, CallbackValue::KotlinFunction(nested) if nested.has(found))
        })
    }
}

#[derive(Clone)]
pub(super) enum JsResult {
    Direct,
    String {
        nullable: bool,
    },
    Reference {
        nullable: bool,
    },
    /// A nullable scalar, which the module reads as whether it is `null` and its value.
    Nullable(Scalar),
    /// A JavaScript function, which the module's export `adapter` makes a Kotlin function value of.
    JsFunction {
        adapter: String,
        nullable: bool,
    },
}

pub(super) enum JsSource {
    Inline(String),
    /// A read of the global the host binds under the name.
    GlobalBinding(String),
    GlobalCall(String),
}

impl JsSource {
    fn global_name(&self) -> Option<&str> {
        match self {
            Self::Inline(_) => None,
            Self::GlobalBinding(name) | Self::GlobalCall(name) => Some(name),
        }
    }
}

/// One imported JavaScript function: its source and how each parameter reaches it.
pub(super) struct JsFunction {
    pub(super) source: JsSource,
    pub(super) crossings: Vec<Crossing>,
    pub(super) result: JsResult,
}

impl JsFunction {
    /// Whether a callback of this function has a value `found` accepts, nested ones included.
    fn callbacks_have(&self, found: fn(&CallbackValue) -> bool) -> bool {
        self.crossings
            .iter()
            .any(|crossing| matches!(crossing, Crossing::Closure(closure) if closure.has(found)))
    }

    /// Whether the loader wraps a JavaScript reference as a Kotlin value for this function.
    fn wraps_references(&self) -> bool {
        matches!(self.result, JsResult::Reference { .. })
            || self.callbacks_have(|value| matches!(value, CallbackValue::Reference { .. }))
    }

    /// Whether the loader makes a Kotlin function value of a JavaScript function for this function.
    fn adapts_js_functions(&self) -> bool {
        matches!(self.result, JsResult::JsFunction { .. })
            || self.callbacks_have(|value| matches!(value, CallbackValue::JsFunction { .. }))
    }

    /// Whether the loader reads a Kotlin string out of the module for this function.
    fn reads_strings(&self) -> bool {
        self.crossings
            .iter()
            .any(|crossing| matches!(crossing, Crossing::String))
            || self.callbacks_have(|value| matches!(value, CallbackValue::String { .. }))
    }

    /// Whether the loader writes a JavaScript string into the module for this function.
    fn writes_strings(&self) -> bool {
        matches!(self.result, JsResult::String { .. })
            || self.callbacks_have(|value| matches!(value, CallbackValue::String { .. }))
    }
}

/// The Kotlin types of a function value, and how each of its values crosses.
pub(super) type FunctionShape = (Vec<Ty>, Ty, ResolvedCallback);

/// How the parameters and the result of a function value cross, with each nested function type
/// resolved: two declarations' callback tables number their entries alike, so only this says
/// whether two function values are of one shape.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct ResolvedCallback {
    pub(super) parameters: Vec<ResolvedCrossing>,
    pub(super) result: ResolvedCrossing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ResolvedCrossing {
    Kotlin(Ty),
    Reference {
        nullable: bool,
    },
    Function {
        nullable: bool,
        callback: Box<ResolvedCallback>,
    },
}

/// The module's JavaScript functions, and the exports that read a string out of the module.
#[derive(Default)]
pub(super) struct JsFunctions {
    functions: Vec<JsFunction>,
    /// The exported `(string) -> length` and `(string, index) -> code unit`, once a function
    /// takes a string.
    string_reader: bool,
    /// The exports that call Kotlin function values, by the parameter and result types they take.
    closure_exports: Vec<(FunctionShape, String)>,
    /// The exports that make a Kotlin function value of a JavaScript function, by the parameter and
    /// result types the function value takes.
    function_value_exports: Vec<((FunctionShape, Vec<String>), String)>,
    /// The package of the external declaration whose operands are being defined: it qualifies the
    /// class name of a function value of a JavaScript function that declaration passes.
    pub(super) declaring_package: Vec<String>,
}

/// The JavaScript source of a function whose body is `js(code)`, as kotlinc writes it.
pub(super) fn arrow_function(parameters: &[String], code: &str, returns_the_call: bool) -> String {
    if returns_the_call {
        format!("({}) => {code}", parameters.join(", "))
    } else {
        format!("({}) => {{ {code} }}", parameters.join(", "))
    }
}

impl JsFunctions {
    /// The export that calls function values of `shape`; `Err` carries the name of one that the
    /// caller must now define.
    pub(super) fn closure_export(&mut self, shape: FunctionShape) -> Result<String, String> {
        Self::export(&mut self.closure_exports, "krusty_call_function", shape)
    }

    /// The export that makes a function value of `shape` of a JavaScript function; `Err` carries
    /// the name of one that the caller must now define.
    pub(super) fn function_value_export(&mut self, shape: FunctionShape) -> Result<String, String> {
        Self::export(
            &mut self.function_value_exports,
            "krusty_js_function_value",
            (shape, self.declaring_package.clone()),
        )
    }

    fn export<Key: PartialEq>(
        exports: &mut Vec<(Key, String)>,
        prefix: &str,
        shape: Key,
    ) -> Result<String, String> {
        if let Some((_, name)) = exports.iter().find(|(known, _)| *known == shape) {
            return Ok(name.clone());
        }
        let name = format!("{prefix}_{}", exports.len());
        exports.push((shape, name.clone()));
        Err(name)
    }

    /// Supply the reserved function `index`, of function type `ty`, from the JavaScript `code`.
    pub(super) fn import(
        &mut self,
        module: &mut Module,
        strings: (u32, u32),
        index: u32,
        ty: u32,
        code: String,
        crossings: Vec<Crossing>,
    ) {
        self.import_typed(
            module,
            strings,
            index,
            ty,
            JsFunction {
                source: JsSource::Inline(code),
                crossings,
                result: JsResult::Direct,
            },
        );
    }

    pub(super) fn import_typed(
        &mut self,
        module: &mut Module,
        strings: (u32, u32),
        index: u32,
        ty: u32,
        function: JsFunction,
    ) {
        if function.reads_strings() && !self.string_reader {
            self.string_reader = true;
            define_string_reader(module, strings);
        }
        module.define_import(
            index,
            FunctionImport {
                module: IMPORT_MODULE.to_string(),
                name: self.functions.len().to_string(),
                ty,
            },
        );
        self.functions.push(function);
    }

    /// An alias for a loader binding at module scope which shadows no requested global.
    pub(super) fn module_binding(&self, base: &str) -> String {
        let mut name = base.to_owned();
        while self
            .functions
            .iter()
            .any(|function| function.source.global_name() == Some(&name))
        {
            name.push('$');
        }
        name
    }

    /// The global reads are ordinary lexical identifier expressions. Declare them outside
    /// the loader's scope, so a host binding such as `memory` names the requested host value.
    pub(super) fn loader_globals(&self, table: &str) -> String {
        let mut declarations = String::new();
        for (index, function) in self.functions.iter().enumerate() {
            let operation = match &function.source {
                JsSource::Inline(_) => continue,
                JsSource::GlobalBinding(binding) => format!("() => {binding}"),
                JsSource::GlobalCall(binding) => {
                    let arguments = if binding == "args" { "$args" } else { "args" };
                    format!("(...{arguments}) => {binding}(...{arguments})")
                }
            };
            declarations.push_str(&format!("  '{index}': {operation},\n"));
        }
        if declarations.is_empty() {
            return declarations;
        }
        format!("const {table} = {{\n{declarations}}};\n")
    }

    /// The loader's `js_code` import object, and what it declares to read strings with.
    /// `exports` names the variable that holds the instance's exports once it exists.
    pub(super) fn loader_imports(&self, exports: &str, table: &str) -> String {
        if self.functions.is_empty() {
            return String::new();
        }
        let mut source = String::new();
        if self.string_reader {
            source.push_str(&format!(
                "const kotlinString = (string) => {{\n  if (string === null) return null;\n  \
                 const length = {exports}.{STRING_LENGTH}(string);\n  let text = '';\n  \
                 for (let index = 0; index < length; index++) {{\n    \
                 text += String.fromCharCode({exports}.{STRING_UNIT}(string, index));\n  }}\n  \
                 return text;\n}};\n"
            ));
        }
        if self.functions.iter().any(JsFunction::writes_strings) {
            source.push_str(&format!(
                "const kotlinStringFromJs = (text, nullable) => {{\n  \
                 if ((text === null || text === undefined) && nullable) return null;\n  \
                 if (typeof text !== 'string') throw new TypeError('Expected a JavaScript string');\n  \
                 const string = {exports}.{NEW_STRING}(text.length);\n  \
                 for (let index = 0; index < text.length; index++) {{\n    \
                 {exports}.{SET_STRING_UNIT}(string, index, text.charCodeAt(index));\n  }}\n  \
                 return string;\n}};\n"
            ));
        }
        if self.functions.iter().any(JsFunction::wraps_references) {
            use super::js_external_reference::BOX_REFERENCE;
            source.push_str(&format!(
                "const kotlinJsReferences = new WeakMap();\n\
                 const kotlinJsReference = (value, nullable) => {{\n  \
                 if (value === null || value === undefined) {{\n    \
                 if (nullable) return null;\n    \
                 throw new TypeError('Expected a non-null JavaScript reference');\n  }}\n  \
                 if (typeof value !== 'object' && typeof value !== 'function') {{\n    \
                 return {exports}.{BOX_REFERENCE}(value);\n  }}\n  \
                 let wrapper = kotlinJsReferences.get(value);\n  \
                 if (wrapper === undefined) {{\n    \
                 wrapper = {exports}.{BOX_REFERENCE}(value);\n    \
                 kotlinJsReferences.set(value, wrapper);\n  }}\n  \
                 return wrapper;\n}};\n"
            ));
        }
        if self.functions.iter().any(|function| {
            function
                .crossings
                .iter()
                .any(|crossing| matches!(crossing, Crossing::Closure(_)))
        }) {
            // One wrapper per Kotlin function value and signature, so the host can compare it.
            source.push_str(
                "const kotlinFunctionWrappers = new WeakMap();\n\
                 const kotlinFunction = (value, key, create) => {\n  \
                 let wrappers = kotlinFunctionWrappers.get(value);\n  \
                 if (wrappers === undefined) {\n    \
                 wrappers = new Map();\n    \
                 kotlinFunctionWrappers.set(value, wrappers);\n  }\n  \
                 let wrapper = wrappers.get(key);\n  \
                 if (wrapper === undefined) {\n    \
                 wrapper = create();\n    \
                 wrappers.set(key, wrapper);\n  }\n  \
                 return wrapper;\n};\n",
            );
        }
        if self.functions.iter().any(JsFunction::adapts_js_functions) {
            // One Kotlin function value per JavaScript function and shape, so Kotlin can compare it.
            source.push_str(
                "const kotlinJsFunctions = new WeakMap();\n\
                 const kotlinJsFunction = (value, nullable, key, create) => {\n  \
                 if (value === null || value === undefined) {\n    \
                 if (nullable) return null;\n    \
                 throw new TypeError('Expected a non-null JavaScript function');\n  }\n  \
                 if (typeof value !== 'function') {\n    \
                 throw new TypeError('Expected a JavaScript function');\n  }\n  \
                 let wrappers = kotlinJsFunctions.get(value);\n  \
                 if (wrappers === undefined) {\n    \
                 wrappers = new Map();\n    \
                 kotlinJsFunctions.set(value, wrappers);\n  }\n  \
                 let wrapper = wrappers.get(key);\n  \
                 if (wrapper === undefined) {\n    \
                 wrapper = create(value);\n    \
                 wrappers.set(key, wrapper);\n  }\n  \
                 return wrapper;\n};\n",
            );
        }
        source.push_str("const js_code = {\n");
        for (name, function) in self.functions.iter().enumerate() {
            let mut parameters = Vec::new();
            let mut arguments = Vec::new();
            for crossing in &function.crossings {
                let slot = parameters.len();
                if let Crossing::Nullable(scalar) = crossing {
                    parameters.push(format!("p{slot}"));
                    parameters.push(format!("p{}", slot + 1));
                    arguments.push(format!(
                        "(p{slot} ? null : {})",
                        scalar.js_value(&format!("p{}", slot + 1))
                    ));
                    continue;
                }
                let parameter = format!("p{slot}");
                arguments.push(match crossing {
                    Crossing::Number | Crossing::Reference => parameter.clone(),
                    Crossing::Closure(closure) => closure.wrapper(exports, &parameter),
                    Crossing::Boolean => format!("Boolean({parameter})"),
                    Crossing::UnsignedInt => format!("({parameter} >>> 0)"),
                    Crossing::UnsignedLong => format!("BigInt.asUintN(64, {parameter})"),
                    Crossing::String => format!("kotlinString({parameter})"),
                    Crossing::Nullable(_) => unreachable!("two parameters, handled above"),
                });
                parameters.push(parameter);
            }
            let call = match &function.source {
                JsSource::Inline(code) => format!("({code})({})", arguments.join(", ")),
                JsSource::GlobalBinding(_) => format!("{table}['{name}']()"),
                JsSource::GlobalCall(_) => format!("{table}['{name}']({})", arguments.join(", ")),
            };
            let result = match &function.result {
                JsResult::Direct => call,
                JsResult::String { nullable } => format!("kotlinStringFromJs({call}, {nullable})"),
                JsResult::Reference { nullable } => {
                    format!("kotlinJsReference({call}, {nullable})")
                }
                JsResult::Nullable(scalar) => format!(
                    "((value) => value === null ? [1, {}] : [0, value])({call})",
                    scalar.zero()
                ),
                JsResult::JsFunction { adapter, nullable } => format!(
                    "kotlinJsFunction({call}, {nullable}, '{adapter}', {exports}.{adapter})"
                ),
            };
            source.push_str(&format!(
                "  '{name}': ({}) => {result},\n",
                parameters.join(", ")
            ));
        }
        source.push_str("};\n");
        source
    }

    /// Whether the loader supplies a `js_code` import object.
    pub(super) fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }
}

const STRING_LENGTH: &str = "krusty_string_length";
const STRING_UNIT: &str = "krusty_string_unit";

/// Export the length and the code units of a string, which is `struct { chars }` (`strings` is
/// `($chars, $String)`), for the loader to read it with.
fn define_string_reader(module: &mut Module, (chars, string): (u32, u32)) {
    let length = module.declare();
    let ty = module.func_type(vec![ValType::nullable(string)], vec![ValType::I32]);
    let mut code = Code::default();
    code.local_get(0).struct_get(string, 0).array_len();
    module.define(
        length,
        Function {
            ty,
            locals: Vec::new(),
            code,
        },
    );
    module.export_function(STRING_LENGTH, length);
    let unit = module.declare();
    let ty = module.func_type(
        vec![ValType::nullable(string), ValType::I32],
        vec![ValType::I32],
    );
    let mut code = Code::default();
    code.local_get(0)
        .struct_get(string, 0)
        .local_get(1)
        .array_get_u(chars);
    module.define(
        unit,
        Function {
            ty,
            locals: Vec::new(),
            code,
        },
    );
    module.export_function(STRING_UNIT, unit);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browser_loader_declares_the_global_table_its_imports_read() {
        let mut functions = JsFunctions::default();
        functions.functions.push(JsFunction {
            source: JsSource::GlobalBinding("globals".to_string()),
            crossings: Vec::new(),
            result: JsResult::Direct,
        });
        let table = functions.module_binding("$krustyGlobals");
        let loader = crate::host::browser_loader(&functions);
        let declaration = functions.loader_globals(&table);
        let imports = functions.loader_imports("exports", &table);
        assert!(!declaration.is_empty() && !imports.is_empty());
        let declared = loader.find(&declaration).expect("the table is declared");
        let used = loader.find(&imports).expect("the imports are declared");
        let instantiated = loader
            .find("WebAssembly.instantiate")
            .expect("the module is instantiated");
        assert!(declared < used && used < instantiated);
        assert_eq!(loader.matches(&declaration).count(), 1);
        assert_eq!(loader.matches(&imports).count(), 1);
    }

    #[test]
    fn a_returned_call_is_an_expression_and_a_made_call_a_block() {
        let parameters = ["message".to_string()];
        assert_eq!(
            arrow_function(&parameters, "console.log(message)", true),
            "(message) => console.log(message)"
        );
        assert_eq!(
            arrow_function(&parameters, "console.log(message)", false),
            "(message) => { console.log(message) }"
        );
    }

    #[test]
    fn a_string_parameter_is_read_before_the_code_runs() {
        let mut module = Module::default();
        let strings = super::super::runtime::Runtime::declare_types(&mut module);
        let ty = module.func_type(vec![ValType::nullable(strings.1)], Vec::new());
        let index = module.declare();
        let mut functions = JsFunctions::default();
        functions.import(
            &mut module,
            strings,
            index,
            ty,
            "(message) => console.log(message)".to_string(),
            vec![Crossing::String],
        );
        assert_eq!(
            functions.loader_imports("exports", "globals"),
            "const kotlinString = (string) => {\n  if (string === null) return null;\n  \
             const length = exports.krusty_string_length(string);\n  let text = '';\n  \
             for (let index = 0; index < length; index++) {\n    \
             text += String.fromCharCode(exports.krusty_string_unit(string, index));\n  }\n  \
             return text;\n};\n\
             const js_code = {\n  \
             '0': (p0) => ((message) => console.log(message))(kotlinString(p0)),\n};\n"
        );
    }

    #[test]
    fn a_typed_method_gets_its_host_receiver_and_scalar_arguments() {
        let mut module = Module::default();
        let strings = super::super::runtime::Runtime::declare_types(&mut module);
        let ty = module.func_type(vec![], vec![]);
        let index = module.declare();
        let mut functions = JsFunctions::default();
        functions.import_typed(
            &mut module,
            strings,
            index,
            ty,
            JsFunction {
                source: JsSource::Inline(
                    "(receiver, flag) => receiver[\"method\"](flag)".to_string(),
                ),
                crossings: vec![Crossing::Reference, Crossing::Boolean],
                result: JsResult::String { nullable: true },
            },
        );
        let source = functions.loader_imports("exports", "globals");
        assert_eq!(
            source.lines().rev().nth(1),
            Some(
                "  '0': (p0, p1) => kotlinStringFromJs(((receiver, flag) => receiver[\"method\"](flag))(p0, Boolean(p1)), true),"
            )
        );
    }

    #[test]
    fn a_global_function_is_called_through_a_loader_binding_with_its_arguments() {
        let mut functions = JsFunctions::default();
        functions.functions.push(JsFunction {
            source: JsSource::GlobalCall("setTimeout".to_string()),
            crossings: vec![Crossing::Number, Crossing::Boolean],
            result: JsResult::Direct,
        });
        let table = functions.module_binding("globals");
        assert_eq!(
            functions.loader_globals(&table),
            "const globals = {\n  '0': (...args) => setTimeout(...args),\n};\n"
        );
        assert_eq!(
            functions.loader_imports("exports", &table),
            "const js_code = {\n  '0': (p0, p1) => globals['0'](p0, Boolean(p1)),\n};\n"
        );
    }

    #[test]
    fn a_closure_wraps_the_function_value_in_a_javascript_function() {
        let closure = Closure {
            export: "krusty_call_function_0".to_string(),
            nullable: true,
            parameters: vec![CallbackValue::Boolean, CallbackValue::Number],
            result: CallbackValue::Unit,
        };
        assert_eq!(
            closure.wrapper("exports", "p0"),
            "(p0 === null ? null : kotlinFunction(p0, 'krusty_call_function_0', () => (...args) => { exports.krusty_call_function_0(p0, (args[0] ? 1 : 0), args[1]); }))"
        );
    }

    #[test]
    fn the_loader_hands_the_host_one_wrapper_per_function_value_and_signature() {
        let mut functions = JsFunctions::default();
        functions.functions.push(JsFunction {
            source: JsSource::GlobalCall("register".to_string()),
            crossings: vec![Crossing::Closure(Closure {
                export: "krusty_call_function_0".to_string(),
                nullable: false,
                parameters: Vec::new(),
                result: CallbackValue::Unit,
            })],
            result: JsResult::Direct,
        });
        assert_eq!(
            functions.loader_imports("exports", "globals"),
            "const kotlinFunctionWrappers = new WeakMap();\n\
             const kotlinFunction = (value, key, create) => {\n  \
             let wrappers = kotlinFunctionWrappers.get(value);\n  \
             if (wrappers === undefined) {\n    \
             wrappers = new Map();\n    \
             kotlinFunctionWrappers.set(value, wrappers);\n  }\n  \
             let wrapper = wrappers.get(key);\n  \
             if (wrapper === undefined) {\n    \
             wrapper = create();\n    \
             wrappers.set(key, wrapper);\n  }\n  \
             return wrapper;\n};\n\
             const js_code = {\n  \
             '0': (p0) => globals['0'](kotlinFunction(p0, 'krusty_call_function_0', () => (...args) => { exports.krusty_call_function_0(p0); })),\n};\n"
        );
    }

    #[test]
    fn a_global_call_reuses_the_wrapped_callback_and_converts_other_arguments() {
        let functions = JsFunctions {
            functions: vec![
                JsFunction {
                    source: JsSource::GlobalCall("exports".into()),
                    crossings: vec![
                        Crossing::Closure(Closure {
                            export: "krusty_call_function_0".to_string(),
                            nullable: false,
                            parameters: Vec::new(),
                            result: CallbackValue::Unit,
                        }),
                        Crossing::Boolean,
                    ],
                    result: JsResult::Direct,
                },
                JsFunction {
                    source: JsSource::GlobalCall("args".into()),
                    crossings: vec![],
                    result: JsResult::Direct,
                },
            ],
            ..JsFunctions::default()
        };
        assert_eq!(functions.module_binding("exports"), "exports$");
        assert_eq!(
            functions.loader_globals("globals"),
            "const globals = {\n  '0': (...args) => exports(...args),\n  '1': (...$args) => args(...$args),\n};\n"
        );
        assert_eq!(
            functions.loader_imports("exports", "globals"),
            "const kotlinFunctionWrappers = new WeakMap();\n\
             const kotlinFunction = (value, key, create) => {\n  \
             let wrappers = kotlinFunctionWrappers.get(value);\n  \
             if (wrappers === undefined) {\n    \
             wrappers = new Map();\n    \
             kotlinFunctionWrappers.set(value, wrappers);\n  }\n  \
             let wrapper = wrappers.get(key);\n  \
             if (wrapper === undefined) {\n    \
             wrapper = create();\n    \
             wrappers.set(key, wrapper);\n  }\n  \
             return wrapper;\n};\n\
             const js_code = {\n  \
             '0': (p0, p1) => globals['0'](kotlinFunction(p0, 'krusty_call_function_0', () => (...args) => { exports.krusty_call_function_0(p0); }), Boolean(p1)),\n  \
             '1': () => globals['1'](),\n};\n"
        );
    }

    #[test]
    fn a_global_function_named_like_the_rest_parameter_is_not_shadowed() {
        let mut functions = JsFunctions::default();
        functions.functions.push(JsFunction {
            source: JsSource::GlobalCall("args".to_string()),
            crossings: vec![Crossing::Number],
            result: JsResult::Direct,
        });
        assert_eq!(
            functions.loader_globals("globals"),
            "const globals = {\n  '0': (...$args) => args(...$args),\n};\n"
        );
    }

    #[test]
    fn global_getters_read_outside_the_loader_and_reserve_their_binding_names() {
        let mut functions = JsFunctions::default();
        for binding in ["globals", "globals$", "exports"] {
            functions.functions.push(JsFunction {
                source: JsSource::GlobalBinding(binding.to_string()),
                crossings: Vec::new(),
                result: JsResult::Direct,
            });
        }
        let table = functions.module_binding("globals");
        assert_eq!(table, "globals$$");
        assert_eq!(
            functions.loader_globals(&table),
            "const globals$$ = {\n  '0': () => globals,\n  '1': () => globals$,\n  '2': () => exports,\n};\n"
        );
        assert_eq!(
            functions.loader_imports("exports", &table),
            "const js_code = {\n  '0': () => globals$$['0'](),\n  '1': () => globals$$['1'](),\n  '2': () => globals$$['2'](),\n};\n"
        );
    }
}
