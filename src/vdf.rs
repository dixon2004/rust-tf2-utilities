use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::mem;

use indexmap::IndexMap;

const MAX_DEPTH: usize = 128;

pub(crate) type Map<'a> = IndexMap<Cow<'a, str>, Value<'a>>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value<'a> {
    Text(Cow<'a, str>),
    Map(Map<'a>),
}

impl<'a> Value<'a> {
    pub(crate) fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            Value::Map(_) => None,
        }
    }

    pub(crate) fn as_map(&self) -> Option<&Map<'a>> {
        match self {
            Value::Text(_) => None,
            Value::Map(map) => Some(map),
        }
    }
}

pub(crate) fn parse(text: &str) -> Result<Map<'_>, VdfError> {
    let mut reader = Reader {
        rest: text.trim_start_matches('\u{feff}'),
    };
    read_blocks(&mut reader).map_err(|message| {
        let read = &text[..text.len() - reader.rest.len()];
        VdfError {
            line: read.matches('\n').count() + 1,
            message,
        }
    })
}

fn read_blocks<'a>(reader: &mut Reader<'a>) -> Result<Map<'a>, &'static str> {
    let mut current = Map::new();
    let mut parents: Vec<(Map, Cow<str>)> = Vec::new();

    loop {
        reader.skip_blank_lines();
        if reader.rest.is_empty() {
            break;
        } else if reader.rest.starts_with('}') {
            let (parent, key) = parents.pop().ok_or("unexpected `}`")?;
            let mut block = mem::replace(&mut current, parent);
            block.shrink_to_fit();
            current.insert(key, Value::Map(block));
        } else {
            let key = reader.quoted()?;
            reader.rest = reader.rest.trim_start_matches([' ', '\t']);
            if reader.rest.starts_with('"') {
                current.insert(key, Value::Text(reader.quoted()?));
            } else {
                // Skip conditions like [$X360]
                if reader.rest.starts_with('[') {
                    reader.skip_line();
                }
                reader.skip_blank_lines();
                if !reader.rest.starts_with('{') {
                    return Err("expected `{`");
                }
                if parents.len() == MAX_DEPTH {
                    return Err("too many blocks inside each other");
                }
                let block = match current.get_mut(&key) {
                    Some(Value::Map(earlier)) => mem::take(earlier),
                    _ => Map::new(),
                };
                parents.push((mem::replace(&mut current, block), key));
            }
        }
        reader.skip_line();
    }

    if parents.is_empty() {
        Ok(current)
    } else {
        Err("a block is never closed")
    }
}

struct Reader<'a> {
    rest: &'a str,
}

impl<'a> Reader<'a> {
    fn skip_line(&mut self) {
        let end = self.rest.find('\n').unwrap_or(self.rest.len());
        self.rest = &self.rest[end..];
    }

    fn skip_blank_lines(&mut self) {
        self.rest = self.rest.trim_start();
        while self.rest.starts_with('/') {
            self.skip_line();
            self.rest = self.rest.trim_start();
        }
    }

    fn quoted(&mut self) -> Result<Cow<'a, str>, &'static str> {
        let text = self.rest.strip_prefix('"').ok_or("expected a quote")?;
        let bytes = text.as_bytes();
        let mut end = 0;
        loop {
            match bytes.get(end) {
                Some(b'"') => break,
                Some(b'\\') => end += 2,
                Some(_) => end += 1,
                None => return Err("a quote is never closed"),
            }
        }
        self.rest = &text[end + 1..];
        Ok(unescape(&text[..end]))
    }
}

fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(char) = chars.next() {
        if char != '\\' {
            result.push(char);
            continue;
        }
        match chars.next() {
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('v') => result.push('\u{b}'),
            Some('b') => result.push('\u{8}'),
            Some('r') => result.push('\r'),
            Some('f') => result.push('\u{c}'),
            Some('a') => result.push('\u{7}'),
            Some(same @ ('\\' | '?' | '"' | '\'')) => result.push(same),
            Some(other) => result.extend(['\\', other]),
            None => result.push('\\'),
        }
    }
    Cow::Owned(result)
}

/// Error when a game file can't be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VdfError {
    pub line: usize,
    pub message: &'static str,
}

impl fmt::Display for VdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl Error for VdfError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(map: &Map) -> String {
        let entries: Vec<String> = map
            .iter()
            .map(|(key, value)| match value {
                Value::Text(text) => format!("{key}={text}"),
                Value::Map(map) => format!("{key}={{{}}}", show(map)),
            })
            .collect();
        entries.join(",")
    }

    #[track_caller]
    fn check(text: &str, expected: &str) {
        assert_eq!(show(&parse(text).unwrap()), expected);
    }

    #[track_caller]
    fn check_error(text: &str, line: usize, message: &'static str) {
        assert_eq!(parse(text), Err(VdfError { line, message }));
    }

    #[test]
    fn reads_nested_blocks() {
        check("", "");
        check(
            "\"a\"\n{\n\"b\" \"1\"\n\"c\"\n{\n}\n\"d\"\"2\"\n}",
            "a={b=1,c={},d=2}",
        );
        check("\"a\"\r\n{\r\n\"b\" \"1\"\r\n}\r\n", "a={b=1}");
    }

    #[test]
    fn merges_blocks_and_replaces_text() {
        check(
            "\"a\"\n{\n\"x\" \"1\"\n\"y\" \"1\"\n}\n\"b\" \"2\"\n\"a\"\n{\n\"y\" \"3\"\n\"z\" \"4\"\n}",
            "a={x=1,y=3,z=4},b=2",
        );
        check("\"a\" \"1\"\n\"b\" \"2\"\n\"a\" \"3\"", "a=3,b=2");
        check(
            "\"a\" \"1\"\n\"b\" \"2\"\n\"a\"\n{\n\"x\" \"1\"\n}",
            "a={x=1},b=2",
        );
        check("\"a\"\n{\n}\n\"a\" \"3\"", "a=3");
    }

    #[test]
    fn reads_escapes_and_line_breaks_in_quotes() {
        check(
            r#""k\"\t" "\\n \n \' \? \x \é""#,
            "k\"\t=\\n \n ' ? \\x \\é",
        );
        check(
            "\"a\" \"one\n// two\n}\"\n\"b\" \"2\"",
            "a=one\n// two\n},b=2",
        );
    }

    #[test]
    fn ignores_comments_and_conditions() {
        check("// one\n\"a\" \"1\" // two\n", "a=1");
        check(
            "\"a\" // two\n// three\n{\n\"b\" \"1\" [!$PC]\n}",
            "a={b=1}",
        );
        check("\"a\" [$X360]\n{\n\"b\" \"1\"\n}", "a={b=1}");
        check("\u{feff}\"a\" \"1\"", "a=1");
    }

    #[test]
    fn broken_text_gives_errors() {
        check_error("\"a\"\n{\n", 3, "a block is never closed");
        check_error("\"a\"\n{\n}\n}", 4, "unexpected `}`");
        check_error("\"a\"", 1, "expected `{`");
        check_error("\"a\"\n\"b\" \"1\"", 2, "expected `{`");
        check_error("\"a\" 1\n{\n}", 1, "expected `{`");
        check_error("\n{", 2, "expected a quote");
        check_error("\n\"a\" \"b\n\n", 2, "a quote is never closed");
        check_error("\"a\\", 1, "a quote is never closed");
        assert_eq!(
            parse("}").unwrap_err().to_string(),
            "line 1: unexpected `}`"
        );
    }

    #[test]
    fn deep_nesting_is_an_error() {
        let nested = |depth| "\"a\"\n{\n".repeat(depth) + &"}\n".repeat(depth);
        assert!(parse(&nested(MAX_DEPTH)).is_ok());
        assert!(parse(&nested(100_000)).is_err());
    }
}
