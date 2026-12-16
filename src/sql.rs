//! Quoting for the SQL the engine builds by hand: string literals, identifiers and paths.

use std::path::Path;

/// A string literal: `'…'`, quotes doubled.
pub fn lit(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// An identifier (database, table, column): `"…"`, quotes doubled.
pub fn ident(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// A path, as a string literal.
pub fn path(p: &Path) -> String {
    lit(&p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_are_doubled_not_escaped() {
        assert_eq!(lit("O'Brien"), "'O''Brien'");
        assert_eq!(ident("my\"db"), "\"my\"\"db\"");
        assert_eq!(
            path(Path::new("/data/it's.parquet")),
            "'/data/it''s.parquet'"
        );
    }
}
