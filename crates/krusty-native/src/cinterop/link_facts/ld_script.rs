//! GNU ld scripts that stand in for a shared library's link name.
//!
//! A distribution often installs `lib<name>.so` as a short linker script rather than a link to the
//! shared object: `GROUP ( /lib64/libpthread.so.0 /usr/lib64/libpthread_nonshared.a )`, or
//! `INPUT(libncurses.so.6 -ltinfo)`. [`inputs`] reads the commands such a script uses to name its
//! inputs, as ld reads them, and refuses any other command by name rather than guess at its
//! effect on the link.

/// One input a script names.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ScriptInput {
    /// A file: absolute, or a name searched for in the library directories.
    File(String),
    /// `-l<name>`, searched for as a `-l` option is.
    Library(String),
}

#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    Open,
    Close,
    Word(&'a str),
}

fn tokens(text: &str) -> Result<Vec<Token<'_>>, String> {
    let mut tokens = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == ';');
        if rest.is_empty() {
            return Ok(tokens);
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            let end = comment
                .find("*/")
                .ok_or_else(|| "has an unterminated comment".to_string())?;
            rest = &comment[end + 2..];
        } else if let Some(after) = rest.strip_prefix('(') {
            tokens.push(Token::Open);
            rest = after;
        } else if let Some(after) = rest.strip_prefix(')') {
            tokens.push(Token::Close);
            rest = after;
        } else {
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | ';'))
                .unwrap_or(rest.len());
            tokens.push(Token::Word(&rest[..end]));
            rest = &rest[end..];
        }
    }
}

/// The inputs the script `text` names, in order. `GROUP`, `INPUT` and the `AS_NEEDED` lists
/// inside them name inputs; `OUTPUT_FORMAT` and `OUTPUT_ARCH` name nothing to link. An input in
/// `AS_NEEDED` is an ordinary input here: krusty's linker records a library as needed only when
/// the program imports from it.
pub(super) fn inputs(text: &str) -> Result<Vec<ScriptInput>, String> {
    let tokens = tokens(text)?;
    let mut tokens = tokens.into_iter().peekable();
    let mut inputs = Vec::new();
    while let Some(token) = tokens.next() {
        let Token::Word(command) = token else {
            return Err("has a parenthesis where a command belongs".to_string());
        };
        if tokens.next() != Some(Token::Open) {
            return Err(format!("has no `(` after `{command}`"));
        }
        match command {
            "GROUP" | "INPUT" => list(&mut tokens, &mut inputs)?,
            "OUTPUT_FORMAT" | "OUTPUT_ARCH" => loop {
                match tokens.next() {
                    Some(Token::Word(_)) => {}
                    Some(Token::Close) => break,
                    Some(Token::Open) | None => {
                        return Err(format!("has a malformed `{command}`"));
                    }
                }
            },
            _ => {
                return Err(format!(
                    "uses the command `{command}`, which krusty does not implement"
                ))
            }
        }
    }
    Ok(inputs)
}

/// The inputs of a `GROUP`, `INPUT` or `AS_NEEDED` list, after its `(` and through its `)`.
fn list<'a>(
    tokens: &mut std::iter::Peekable<impl Iterator<Item = Token<'a>>>,
    inputs: &mut Vec<ScriptInput>,
) -> Result<(), String> {
    loop {
        match tokens.next() {
            Some(Token::Close) => return Ok(()),
            Some(Token::Word("AS_NEEDED")) if tokens.peek() == Some(&Token::Open) => {
                tokens.next();
                list(tokens, inputs)?;
            }
            Some(Token::Word(word)) => inputs.push(match word.strip_prefix("-l") {
                Some(name) if !name.is_empty() => ScriptInput::Library(name.to_string()),
                _ => ScriptInput::File(word.to_string()),
            }),
            Some(Token::Open) => return Err("has a `(` inside an input list".to_string()),
            None => return Err("has an input list with no `)`".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> ScriptInput {
        ScriptInput::File(path.to_string())
    }

    #[test]
    fn glibc_scripts_name_their_shared_objects_and_archives() {
        // glibc 2.19's `libpthread.so`, as Kotlin/Native's linux_x64 sysroot installs it.
        assert_eq!(
            inputs(
                "/* GNU ld script\n   Use the shared library, but some functions are only in\n   \
                 the static library, so try that secondarily.  */\n\
                 OUTPUT_FORMAT(elf64-x86-64)\n\
                 GROUP ( /lib64/libpthread.so.0 /usr/lib64/libpthread_nonshared.a )\n"
            ),
            Ok(vec![
                file("/lib64/libpthread.so.0"),
                file("/usr/lib64/libpthread_nonshared.a"),
            ])
        );
        // glibc 2.39's `libc.so` and `libm.so`, with their nested `AS_NEEDED` lists.
        assert_eq!(
            inputs(
                "/* GNU ld script\n*/\nOUTPUT_FORMAT(elf64-x86-64)\n\
                 GROUP ( /lib/x86_64-linux-gnu/libc.so.6 \
                 /usr/lib/x86_64-linux-gnu/libc_nonshared.a  \
                 AS_NEEDED ( /lib64/ld-linux-x86-64.so.2 ) )\n"
            ),
            Ok(vec![
                file("/lib/x86_64-linux-gnu/libc.so.6"),
                file("/usr/lib/x86_64-linux-gnu/libc_nonshared.a"),
                file("/lib64/ld-linux-x86-64.so.2"),
            ])
        );
        assert_eq!(
            inputs("OUTPUT_ARCH(aarch64);GROUP(libm.so.6,AS_NEEDED(libmvec.so.1))"),
            Ok(vec![file("libm.so.6"), file("libmvec.so.1")])
        );
    }

    #[test]
    fn an_input_list_names_libraries_by_their_link_option() {
        assert_eq!(
            inputs("INPUT(libncurses.so.6 -ltinfo)"),
            Ok(vec![
                file("libncurses.so.6"),
                ScriptInput::Library("tinfo".to_string())
            ])
        );
    }

    #[test]
    fn a_command_krusty_does_not_implement_is_refused_by_name() {
        assert_eq!(
            inputs("SEARCH_DIR(/opt/lib) INPUT(libz.so.1)"),
            Err("uses the command `SEARCH_DIR`, which krusty does not implement".to_string())
        );
        assert_eq!(
            inputs("GROUP ( libz.so.1"),
            Err("has an input list with no `)`".to_string())
        );
        assert_eq!(
            inputs("GROUP libz.so.1"),
            Err("has no `(` after `GROUP`".to_string())
        );
        assert_eq!(
            inputs("/* unterminated"),
            Err("has an unterminated comment".to_string())
        );
    }
}
