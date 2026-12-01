//! Exact reference-compiler diagnostic parsing shared by every test binary.
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub struct CompilerError {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

/// Extract every rendered compiler error in emission order. The scratch-directory prefixes differ
/// between invocations, so the stable source filename is the location boundary compared by tests.
pub fn compiler_errors(output: &str) -> Vec<CompilerError> {
    rendered_diagnostics(output, "error:")
}

pub(crate) fn rendered_diagnostics(output: &str, severity: &str) -> Vec<CompilerError> {
    output
        .lines()
        .filter_map(|rendered| {
            let (location, message) = rendered.split_once(severity)?;
            let location = location.trim().trim_end_matches(':');
            let mut fields = location.rsplitn(3, ':');
            let column = fields.next()?.trim().parse().ok()?;
            let line = fields.next()?.trim().parse().ok()?;
            let path = fields.next()?.trim();
            Some(CompilerError {
                file: Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_string(),
                line,
                column,
                message: message.trim().to_string(),
            })
        })
        .collect()
}

/// The error blocks of a reference compiler's stderr, excluding its trailing source and caret.
pub fn reference_error_blocks_from(stderr: &str) -> Vec<String> {
    error_blocks(stderr, true)
}

pub(crate) fn error_blocks(stderr: &str, excerpted: bool) -> Vec<String> {
    let located = |line: &str| {
        line.split_once(": error: ")
            .or_else(|| line.split_once(": warning: "))
            .or_else(|| line.split_once(": info: "))
            .is_some_and(|(location, _)| location.rsplitn(3, ':').count() == 3)
    };
    let mut blocks = Vec::new();
    let mut lines = stderr.lines().peekable();
    while let Some(line) = lines.next() {
        if !located(line) || !line.contains(": error: ") {
            continue;
        }
        let Some(header) = render_errors(line).pop() else {
            continue;
        };
        let mut continuation = Vec::new();
        while let Some(next) = lines.peek() {
            if located(next) || next.starts_with("krusty:") {
                break;
            }
            continuation.push(format!("| {}", lines.next().expect("peeked line")));
        }
        let caret = |line: &String| line.trim_start_matches("| ").trim().starts_with('^');
        if excerpted && continuation.last().is_some_and(caret) {
            continuation.truncate(continuation.len().saturating_sub(2));
        }
        blocks.push(header);
        blocks.extend(continuation);
    }
    blocks
}

pub(crate) fn render_errors(stderr: &str) -> Vec<String> {
    compiler_errors(stderr)
        .into_iter()
        .map(|error| {
            format!(
                "{}:{}:{}: {}",
                error.file, error.line, error.column, error.message
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// A compiler report, as a complete ordered ledger.
//
// A test that greps a report for one sentence cannot see a second diagnostic the compiler started
// or stopped producing, and a `filter_map` that skips what it cannot parse removes the line from
// the comparison rather than failing on it. Everything here keeps every ERROR the compiler
// printed, in order, and fails on one it cannot read.
// ---------------------------------------------------------------------------------------------

/// One reported error: where it is and what it says.
#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reported {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub rendered: String,
}

impl std::fmt::Display for Reported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.rendered
        )
    }
}

/// Whether `bytes` contains a CALL to `callee` — a method reference an instruction names, rather
/// than the name appearing anywhere in the class.
///
/// A spliced inline function's name still occurs in the class: its inline-depth marker
/// (`$i$f$<callee>`) is a debug-table entry, and the source map names the file it came from. Those
/// are not calls, and the reference compiler emits them too, so a byte search for the name answers
/// a different question from the one a splice test is asking. `invokedynamic` is not a call of
/// `callee`: its bootstrap name is not the function the splice removed.
#[allow(dead_code)]
pub fn class_calls_method(bytes: &[u8], callee: &str) -> bool {
    let bodies = krusty::jvm::classreader::ClassBodies::parse(std::sync::Arc::new(bytes.to_vec()))
        .expect("class under call inspection parses");
    let methods = bodies
        .coded_methods()
        .map(|(name, descriptor)| (name.to_string(), descriptor.to_string()))
        .collect::<Vec<_>>();
    for (name, descriptor) in methods {
        let code = bodies
            .method_code(&name, &descriptor)
            .unwrap_or_else(|| panic!("coded method {name}{descriptor} has no readable body"));
        let instructions = krusty::jvm::inline::disassemble(&code.code)
            .unwrap_or_else(|| panic!("coded method {name}{descriptor} does not disassemble"));
        for instruction in &instructions {
            if let Some((_, method, _, _)) =
                krusty::jvm::inline::invoked_method(instruction, &code.source_cp)
            {
                if method == callee {
                    return true;
                }
            }
        }
    }
    false
}

/// Every error a compiler printed, complete and in the order it printed them.
///
/// Severity is the only filter: a line that carries `: error: ` is kept, and one that does so and
/// cannot be read as a position panics instead of disappearing. Only the file NAME is retained —
/// both compilers print a path, and the directory each happened to use is not the subject of any
/// comparison.
#[allow(dead_code)]
pub fn reported(report: &str) -> Vec<Reported> {
    report
        .lines()
        .filter(|line| line.contains(": error: "))
        .map(|line| {
            let (position, message) = line
                .split_once(": error: ")
                .expect("an error line carries the severity it was selected by");
            let mut position = position.rsplit(':');
            let mut field = |what: &str| {
                position
                    .next()
                    .unwrap_or_else(|| panic!("an error line states its {what}: {line}"))
            };
            let column = field("column");
            let number = field("line");
            let path = std::path::Path::new(field("file"));
            let parse = |what: &str, text: &str| {
                text.parse::<u32>()
                    .unwrap_or_else(|_| panic!("an error line's {what} is a number: {line}"))
            };
            Reported {
                file: path
                    .file_name()
                    .unwrap_or_else(|| panic!("an error line names a file: {line}"))
                    .to_string_lossy()
                    .into_owned(),
                line: parse("line", number),
                column: parse("column", column),
                rendered: message.trim_end().to_string(),
            }
        })
        .collect::<Vec<_>>()
}

/// The same ledger, rendered one entry per line — the form an expectation is written in.
#[allow(dead_code)]
pub fn ledger(report: &str) -> Vec<String> {
    reported(report).iter().map(Reported::to_string).collect()
}
