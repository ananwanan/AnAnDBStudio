use crate::schema::MAX_METADATA_TEXT_BYTES;

use super::{ChangeResult, SchemaObjectKind, identifier};

pub(super) struct Tokens<'a> {
    rest: &'a str,
    position: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Token<'a> {
    pub text: &'a str,
    pub start: usize,
    pub end: usize,
}

impl Token<'_> {
    pub fn is(self, keyword: &str) -> bool {
        self.text.eq_ignore_ascii_case(keyword)
    }

    pub fn identifier(self) -> String {
        let quote = self.text.as_bytes().first().copied();
        match quote {
            Some(b'[') => self.text[1..self.text.len() - 1].to_owned(),
            Some(b'"' | b'\'' | b'`') => {
                let quote = char::from(quote.unwrap_or_default());
                self.text[1..self.text.len() - 1]
                    .replace(&format!("{quote}{quote}"), &quote.to_string())
            }
            _ => self.text.to_owned(),
        }
    }
}

impl<'a> Tokens<'a> {
    pub fn new(sql: &'a str) -> Self {
        Self {
            rest: sql,
            position: 0,
        }
    }

    fn consume(&mut self, len: usize) {
        self.rest = &self.rest[len..];
        self.position += len;
    }

    pub fn next(&mut self) -> ChangeResult<Option<Token<'a>>> {
        loop {
            let len = self.rest.len();
            let trimmed = self
                .rest
                .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\u{feff}');
            self.consume(len - trimmed.len());
            if self.rest.starts_with("--") {
                self.consume(self.rest.find('\n').unwrap_or(self.rest.len()));
            } else if let Some(comment) = self.rest.strip_prefix("/*") {
                let end = comment.find("*/").ok_or("Unterminated SQLite comment")? + 4;
                self.consume(end);
            } else {
                break;
            }
        }
        let bytes = self.rest.as_bytes();
        let Some(&first) = bytes.first() else {
            return Ok(None);
        };
        let len = match first {
            b'\'' | b'"' | b'`' => {
                let mut matching = bytes[1..]
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &byte)| (byte == first).then_some(index + 1))
                    .peekable();
                loop {
                    let index = matching.next().ok_or("Unterminated SQLite quoted token")?;
                    if matching.peek() == Some(&(index + 1)) {
                        matching.next();
                    } else {
                        break index + 1;
                    }
                }
            }
            b'[' => {
                self.rest
                    .find(']')
                    .ok_or("Unterminated SQLite bracket identifier")?
                    + 1
            }
            byte if identifier_byte(byte) => bytes
                .iter()
                .position(|&byte| !identifier_byte(byte))
                .unwrap_or(bytes.len()),
            _ => 1,
        };
        let token = Token {
            text: &self.rest[..len],
            start: self.position,
            end: self.position + len,
        };
        self.consume(len);
        Ok(Some(token))
    }

    pub fn required(&mut self) -> ChangeResult<Token<'a>> {
        self.next()?
            .ok_or_else(|| "Incomplete SQLite definition".into())
    }
}

fn identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

pub(super) fn keyword(kind: SchemaObjectKind) -> &'static str {
    match kind {
        SchemaObjectKind::Table => "TABLE",
        SchemaObjectKind::View => "VIEW",
        SchemaObjectKind::Index => "INDEX",
        SchemaObjectKind::Trigger => "TRIGGER",
    }
}

pub(super) fn references_name(sql: &str, name: &str) -> bool {
    let mut tokens = Tokens::new(sql);
    loop {
        match tokens.next() {
            Ok(Some(token)) if token.identifier().eq_ignore_ascii_case(name) => return true,
            Ok(Some(_)) => {}
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
}

pub(crate) fn validate_expression(expression: &str) -> Result<(), &'static str> {
    if expression.trim().is_empty() || expression.len() > 4096 || expression.contains('\0') {
        return Err("SQL expressions must contain 1–4096 bytes and cannot contain NUL");
    }
    let mut tokens = Tokens::new(expression);
    let mut depth = 0u32;
    let mut has_token = false;
    while let Some(token) = tokens.next().map_err(|_| "Incomplete SQLite expression")? {
        has_token = true;
        match token.text {
            "(" => depth += 1,
            ")" => depth = depth.checked_sub(1).ok_or("Unbalanced SQLite expression")?,
            ";" => return Err("Statement separators are not allowed in SQLite expressions"),
            "," if depth == 0 => return Err("Expected one SQLite expression"),
            _ => {}
        }
    }
    if depth != 0 || !has_token {
        return Err("Incomplete SQLite expression");
    }
    Ok(())
}

pub(super) fn rename_table_definition(
    ddl: &str,
    name: &str,
    temporary: &str,
) -> ChangeResult<String> {
    let qualified = qualify_definition(SchemaObjectKind::Table, name, ddl)?;
    let mut tokens = Tokens::new(&qualified);
    tokens.required()?;
    tokens.required()?;
    tokens.required()?;
    tokens.required()?;
    let source = tokens.required()?;
    Ok(format!(
        "{}{}{}",
        &qualified[..source.start],
        identifier(temporary),
        &qualified[source.end..]
    ))
}

pub(super) fn qualify_definition(
    kind: SchemaObjectKind,
    name: &str,
    ddl: &str,
) -> ChangeResult<String> {
    if ddl.len() > MAX_METADATA_TEXT_BYTES || ddl.contains('\0') {
        return Err("SQLite definition must fit within 64 KiB and cannot contain NUL".into());
    }
    let mut tokens = Tokens::new(ddl);
    if !tokens.required()?.is("CREATE") {
        return Err("Expected CREATE in the SQLite definition".into());
    }
    let mut kind_token = tokens.required()?;
    if kind == SchemaObjectKind::Index && kind_token.is("UNIQUE") {
        kind_token = tokens.required()?;
    }
    if !kind_token.is(keyword(kind)) {
        return Err(format!("Expected CREATE {}", keyword(kind)));
    }

    let mut source = tokens.required()?;
    let mut next = tokens.required()?;
    if source.is("IF") && next.is("NOT") {
        return Err("Remove IF NOT EXISTS so SQLite can verify the object was created".into());
    }
    let start = source.start;
    if next.is(".") {
        if !source.identifier().eq_ignore_ascii_case("main") {
            return Err("Only objects in main can be defined".into());
        }
        source = tokens.required()?;
        next = tokens.required()?;
    }
    if !source.identifier().eq_ignore_ascii_case(name) {
        return Err("The name in CREATE must match the selected SQLite object".into());
    }
    if kind == SchemaObjectKind::Table && !next.is("(") {
        return Err("Expected a complete CREATE TABLE column definition".into());
    }
    if kind == SchemaObjectKind::Index && !next.is("ON") {
        return Err("Expected an index table after ON".into());
    }
    let qualified = format!(
        "{}main.{}{}",
        &ddl[..start],
        identifier(name),
        &ddl[source.end..]
    );
    if qualified.len() > MAX_METADATA_TEXT_BYTES {
        return Err("SQLite definition exceeds the 64 KiB schema metadata limit".into());
    }
    Ok(qualified)
}
