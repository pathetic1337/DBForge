//! SQL text utilities: tokenizer, statement splitter, beautifier, minifier.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tok {
    Space,
    Comment,
    Str,
    QuotedIdent,
    Number,
    Word,
    Punct,
    Param,
}

pub const KEYWORDS: &[&str] = &[
    "ADD", "ALL", "ALTER", "ANALYZE", "AND", "ANY", "AS", "ASC", "AUTO_INCREMENT", "AUTOINCREMENT", "BEFORE", "BEGIN", "BETWEEN", "BIGINT",
    "BINARY", "BLOB", "BOOLEAN", "BOTH", "BY", "CALL", "CASCADE", "CASE", "CAST", "CHANGE", "CHAR", "CHARACTER", "CHECK", "COLLATE", "COLUMN",
    "COMMENT", "COMMIT", "CONSTRAINT", "CREATE", "CROSS", "CURRENT_DATE", "CURRENT_TIME", "CURRENT_TIMESTAMP", "DATABASE", "DATABASES", "DATE",
    "DATETIME", "DECIMAL", "DECLARE", "DEFAULT", "DELETE", "DELIMITER", "DESC", "DESCRIBE", "DISTINCT", "DO", "DOUBLE", "DROP", "EACH", "ELSE",
    "ELSEIF", "END", "ENGINE", "ENUM", "ESCAPE", "EVENT", "EXCEPT", "EXISTS", "EXPLAIN", "FALSE", "FETCH", "FILTER", "FIRST", "FLOAT", "FOR", "FOREIGN",
    "FROM", "FULL", "FUNCTION", "GENERATED", "GRANT", "GROUP", "HAVING", "IDENTITY", "IF", "IGNORE", "ILIKE", "IN", "INDEX", "INNER", "INSERT", "INT",
    "INTEGER", "INTERSECT", "INTERVAL", "INTO", "IS", "JOIN", "JSON", "KEY", "KEYS", "KILL", "LANGUAGE", "LAST", "LATERAL", "LEADING", "LEFT", "LIKE",
    "LIMIT", "LOCK", "LONGTEXT", "LOOP", "MATERIALIZED", "MEDIUMTEXT", "MODIFY", "NATURAL", "NOT", "NULL", "NULLS", "NUMERIC", "OFFSET", "ON",
    "OR", "ORDER", "OUTER", "OVER", "PARTITION", "PRIMARY", "PROCEDURE", "RANGE", "REAL", "RECURSIVE", "REFERENCES", "RENAME", "REPEAT", "REPLACE",
    "RESTRICT", "RETURN", "RETURNING", "RETURNS", "REVOKE", "RIGHT", "ROLLBACK", "ROW", "ROWS", "SCHEMA", "SELECT", "SEQUENCE", "SERIAL", "SET",
    "SHOW", "SMALLINT", "START", "TABLE", "TABLES", "TEMPORARY", "TEXT", "THEN", "TIME", "TIMESTAMP", "TINYINT", "TO", "TOP", "TRAILING", "TRANSACTION",
    "TRIGGER", "TRUE", "TRUNCATE", "UNION", "UNIQUE", "UNSIGNED", "UPDATE", "USE", "USING", "VALUES", "VARCHAR", "VIEW", "WHEN", "WHERE", "WHILE",
    "WINDOW", "WITH", "VACUUM", "PRAGMA", "OWNER", "RETURNING", "CONFLICT", "NOTHING", "DUPLICATE",
];

pub const FUNCTIONS: &[&str] = &[
    "ABS", "AVG", "COALESCE", "CONCAT", "CONCAT_WS", "COUNT", "DATE_FORMAT", "DATE_ADD", "DATE_SUB", "DATEDIFF", "EXTRACT", "FLOOR", "CEIL",
    "GREATEST", "GROUP_CONCAT", "IFNULL", "ISNULL", "LEAST", "LENGTH", "LOWER", "LTRIM", "MAX", "MIN", "MOD", "NOW", "NULLIF", "RAND", "RANDOM",
    "ROUND", "ROW_NUMBER", "RANK", "DENSE_RANK", "LAG", "LEAD", "RTRIM", "SUBSTRING", "SUBSTR", "SUM", "TRIM", "UPPER", "UUID", "STRING_AGG",
    "ARRAY_AGG", "JSON_EXTRACT", "JSON_OBJECT", "JSON_ARRAYAGG", "TO_CHAR", "TO_DATE", "STRFTIME", "DATE_TRUNC", "REPLACE", "INSTR", "POSITION",
    "CURDATE", "CURTIME", "UNIX_TIMESTAMP", "FROM_UNIXTIME", "YEAR", "MONTH", "DAY", "HOUR", "MINUTE", "SECOND", "MD5", "SHA1", "SHA2",
];

pub fn is_keyword(w: &str) -> bool {
    let u = w.to_ascii_uppercase();
    KEYWORDS.binary_search(&u.as_str()).is_ok() || KEYWORDS.contains(&u.as_str())
}
pub fn is_function(w: &str) -> bool {
    let u = w.to_ascii_uppercase();
    FUNCTIONS.contains(&u.as_str())
}

/// Tokenize SQL into (kind, start, end) byte ranges. Never fails.
pub fn tokenize(s: &str) -> Vec<(Tok, usize, usize)> {
    tokenize_opts(s, true)
}

pub fn tokenize_opts(s: &str, dollar_quotes: bool) -> Vec<(Tok, usize, usize)> {
    let b = s.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        let start = i;
        let kind;
        if c.is_ascii_whitespace() {
            while i < n && b[i].is_ascii_whitespace() {
                i += 1;
            }
            kind = Tok::Space;
        } else if c == b'-' && i + 1 < n && b[i + 1] == b'-' || c == b'#' {
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            kind = Tok::Comment;
        } else if c == b'/' && i + 1 < n && b[i + 1] == b'*' {
            i += 2;
            while i < n && !(b[i] == b'*' && i + 1 < n && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(n);
            kind = Tok::Comment;
        } else if c == b'\'' || c == b'"' || c == b'`' {
            let q = c;
            i += 1;
            while i < n {
                if b[i] == b'\\' && q == b'\'' && i + 1 < n {
                    i += 2;
                    continue;
                }
                if b[i] == q {
                    if i + 1 < n && b[i + 1] == q {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            kind = if q == b'\'' { Tok::Str } else { Tok::QuotedIdent };
        } else if dollar_quotes && c == b'$' && dollar_tag(&b[i..]).is_some() {
            let tag = dollar_tag(&b[i..]).unwrap();
            i += tag.len();
            loop {
                if i >= n {
                    break;
                }
                if b[i..].starts_with(tag) {
                    i += tag.len();
                    break;
                }
                i += 1;
            }
            kind = Tok::Str;
        } else if c.is_ascii_digit() || (c == b'.' && i + 1 < n && b[i + 1].is_ascii_digit()) {
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
            kind = Tok::Number;
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$' || b[i] >= 0x80) {
                i += 1;
            }
            kind = Tok::Word;
        } else if (c == b':' || c == b'@' || c == b'?') && i + 1 < n && (b[i + 1].is_ascii_alphanumeric() || b[i + 1] == b'_') && !(c == b':' && i > 0 && b[i - 1] == b':') {
            i += 1;
            while i < n && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            kind = Tok::Param;
        } else {
            i += 1;
            // keep multi-byte utf8 punctuation together
            while i < n && (b[i] & 0xC0) == 0x80 {
                i += 1;
            }
            kind = Tok::Punct;
        }
        out.push((kind, start, i));
    }
    out
}

fn dollar_tag(b: &[u8]) -> Option<&[u8]> {
    // $$ or $tag$
    if b.len() < 2 {
        return None;
    }
    let mut j = 1;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
        j += 1;
    }
    if j < b.len() && b[j] == b'$' {
        if j > 1 && b[1].is_ascii_digit() {
            return None; // $1 parameter
        }
        Some(&b[..=j])
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub sql: String,
    /// byte offset of the statement inside the original text
    pub start: usize,
    pub end: usize,
}

/// Split a script into statements. Supports quotes, comments, PostgreSQL dollar
/// quoting, the MySQL client `DELIMITER` command and BEGIN..END blocks in
/// CREATE TRIGGER/PROCEDURE/FUNCTION statements.
pub fn split_statements(text: &str) -> Vec<Stmt> {
    let mut out = Vec::new();
    let mut delim = ";".to_string();
    let mut toks = tokenize(text);
    let mut cur_start: Option<usize> = None;
    let mut depth = 0i32;
    let mut block_capable = false;
    let mut words_in_stmt: Vec<String> = Vec::new();
    let mut ti = 0;
    let push = |out: &mut Vec<Stmt>, s: usize, e: usize| {
        let sql = text[s..e].trim();
        if !sql.is_empty() && !is_only_comments(sql) {
            let lead = text[s..e].len() - text[s..e].trim_start().len();
            out.push(Stmt { sql: sql.to_string(), start: s + lead, end: e });
        }
    };
    while ti < toks.len() {
        let (k, s, e) = toks[ti];
        // DELIMITER command at the start of a line, outside a statement
        if k == Tok::Word && cur_start.is_none() && text[s..e].eq_ignore_ascii_case("delimiter") {
            let line_end = text[e..].find('\n').map(|x| e + x).unwrap_or(text.len());
            let nd = text[e..line_end].trim();
            if !nd.is_empty() {
                delim = nd.to_string();
            }
            // re-tokenize the rest: a custom delimiter like $$ must not start a dollar quote
            toks = tokenize_opts(&text[line_end..], !delim.contains('$'))
                .into_iter()
                .map(|(k, a, b)| (k, a + line_end, b + line_end))
                .collect();
            ti = 0;
            continue;
        }
        if cur_start.is_none() && k != Tok::Space && k != Tok::Comment {
            cur_start = Some(s);
            depth = 0;
            block_capable = false;
            words_in_stmt.clear();
        }
        if k == Tok::Word {
            let w = text[s..e].to_ascii_uppercase();
            if words_in_stmt.len() < 8 {
                words_in_stmt.push(w.clone());
                if words_in_stmt.first().map(|x| x == "CREATE").unwrap_or(false)
                    && ["TRIGGER", "PROCEDURE", "FUNCTION", "EVENT"].contains(&w.as_str())
                {
                    block_capable = true;
                }
            }
            if block_capable && delim == ";" {
                match w.as_str() {
                    "BEGIN" => {
                        // BEGIN TRANSACTION / BEGIN; inside SQLite triggers is still a block
                        depth += 1;
                    }
                    "CASE" if depth > 0 => depth += 1,
                    "END" if depth > 0 => {
                        // look at the next word: END IF / END LOOP / END WHILE don't close BEGIN
                        let mut nj = ti + 1;
                        while nj < toks.len() && toks[nj].0 == Tok::Space {
                            nj += 1;
                        }
                        let next = if nj < toks.len() && toks[nj].0 == Tok::Word { text[toks[nj].1..toks[nj].2].to_ascii_uppercase() } else { String::new() };
                        if !["IF", "LOOP", "WHILE", "REPEAT", "FOR"].contains(&next.as_str()) {
                            depth -= 1;
                        }
                    }
                    _ => {}
                }
            }
        }
        // delimiter detection
        if k != Tok::Str && k != Tok::Comment && k != Tok::QuotedIdent && depth <= 0 {
            if delim == ";" {
                if k == Tok::Punct && &text[s..e] == ";" {
                    if let Some(cs) = cur_start.take() {
                        push(&mut out, cs, s);
                    }
                    ti += 1;
                    continue;
                }
            } else if let Some(p) = text.get(s..e.max(s + delim.len()).min(text.len())).and_then(|t| t.find(delim.as_str())) {
                // identifiers may swallow the delimiter (e.g. `END$$`), so search inside the token
                let at = s + p;
                if let Some(cs) = cur_start.take() {
                    push(&mut out, cs, at);
                }
                let skip_to = at + delim.len();
                while ti < toks.len() && toks[ti].1 < skip_to {
                    ti += 1;
                }
                continue;
            }
        }
        ti += 1;
    }
    if let Some(cs) = cur_start {
        push(&mut out, cs, text.len());
    }
    out
}

fn is_only_comments(s: &str) -> bool {
    tokenize(s).iter().all(|(k, _, _)| *k == Tok::Space || *k == Tok::Comment)
}

/// Find the statement that contains byte offset `pos` (cursor).
pub fn statement_at(text: &str, pos: usize) -> Option<Stmt> {
    let stmts = split_statements(text);
    let mut best: Option<Stmt> = None;
    for s in stmts {
        if pos >= s.start && pos <= s.end + 1 {
            return Some(s);
        }
        if s.start <= pos {
            best = Some(s);
        }
    }
    best
}

pub fn first_word(sql: &str) -> String {
    for (k, s, e) in tokenize(sql) {
        if k == Tok::Word {
            return sql[s..e].to_ascii_uppercase();
        }
        if k != Tok::Space && k != Tok::Comment {
            return String::new();
        }
    }
    String::new()
}

/// Whether a statement is expected to produce rows.
pub fn returns_rows(sql: &str) -> bool {
    matches!(
        first_word(sql).as_str(),
        "SELECT" | "SHOW" | "WITH" | "DESCRIBE" | "DESC" | "EXPLAIN" | "PRAGMA" | "VALUES" | "TABLE" | "CALL" | "ANALYZE" | "CHECK" | "OPTIMIZE" | "REPAIR" | "HELP"
    )
}

pub fn minify(sql: &str) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for (k, s, e) in tokenize(sql) {
        match k {
            Tok::Comment => {}
            Tok::Space => {
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            }
            _ => {
                let t = &sql[s..e];
                if k == Tok::Punct && out.ends_with(' ') && matches!(t, "," | ")" | ";") {
                    out.pop();
                }
                out.push_str(t);
                last_space = k == Tok::Punct && matches!(t, "(" | ",");
                if last_space && t == "," {
                    out.push(' ');
                }
            }
        }
    }
    out.trim().to_string()
}

/// A simple but readable SQL formatter.
pub fn beautify(sql: &str, upper_keywords: bool) -> String {
    let stmts = split_statements(sql);
    if stmts.len() > 1 {
        return stmts.iter().map(|s| beautify_one(&s.sql, upper_keywords) + ";").collect::<Vec<_>>().join("\n\n");
    }
    let one = beautify_one(sql.trim().trim_end_matches(';'), upper_keywords);
    if sql.trim().ends_with(';') {
        one + ";"
    } else {
        one
    }
}

fn beautify_one(sql: &str, upper: bool) -> String {
    const NL_BEFORE: &[&str] = &[
        "SELECT", "FROM", "WHERE", "GROUP", "ORDER", "HAVING", "LIMIT", "OFFSET", "UNION", "EXCEPT", "INTERSECT", "VALUES", "SET", "LEFT", "RIGHT",
        "INNER", "OUTER", "FULL", "CROSS", "JOIN", "ON", "AND", "OR", "RETURNING", "WINDOW", "INSERT", "UPDATE", "DELETE",
    ];
    let toks: Vec<(Tok, String)> = tokenize(sql)
        .into_iter()
        .filter(|(k, _, _)| *k != Tok::Space)
        .map(|(k, s, e)| (k, sql[s..e].to_string()))
        .collect();
    let mut out = String::new();
    let mut indent: i32 = 0;
    // stack of paren kinds: true = subquery (indent), false = inline
    let mut parens: Vec<bool> = Vec::new();
    let mut prev_upper = String::new();
    let mut in_select_list = false;
    let mut case_depth = 0;
    let nl = |out: &mut String, indent: i32| {
        while out.ends_with(' ') {
            out.pop();
        }
        if !out.is_empty() {
            out.push('\n');
        }
        for _ in 0..indent.max(0) {
            out.push_str("  ");
        }
    };
    let mut i = 0;
    while i < toks.len() {
        let (k, t) = &toks[i];
        let u = t.to_ascii_uppercase();
        let base_indent = parens.iter().filter(|x| **x).count() as i32;
        match k {
            Tok::Word => {
                let kw = is_keyword(t) || is_function(t);
                let text = if upper && kw { u.clone() } else { t.clone() };
                let is_join_mod = matches!(u.as_str(), "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS" | "NATURAL");
                let after_join_mod = matches!(prev_upper.as_str(), "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS" | "NATURAL");
                let between_and = u == "AND" && toks[..i].iter().rev().take(4).any(|(_, x)| x.eq_ignore_ascii_case("BETWEEN"));
                if NL_BEFORE.contains(&u.as_str())
                    && case_depth == 0
                    && !(u == "JOIN" && after_join_mod)
                    && !(u == "OUTER" && after_join_mod)
                    && !between_and
                    && !(u == "SET" && prev_upper == "CHARACTER")
                    && !(u == "UPDATE" && prev_upper == "ON")
                    && !(u == "DELETE" && prev_upper == "ON")
                    && !(prev_upper == "(" && u == "SELECT" && false)
                {
                    let extra = if matches!(u.as_str(), "AND" | "OR" | "ON") { 1 } else { 0 };
                    indent = base_indent + extra;
                    nl(&mut out, indent);
                    out.push_str(&text);
                    out.push(' ');
                    in_select_list = u == "SELECT";
                    if matches!(u.as_str(), "SELECT" | "FROM" | "WHERE" | "SET" | "VALUES" | "HAVING") {
                        indent = base_indent + 1;
                    }
                } else {
                    if u == "CASE" {
                        case_depth += 1;
                    } else if u == "END" && case_depth > 0 {
                        case_depth -= 1;
                    }
                    let _ = is_join_mod;
                    out.push_str(&text);
                    out.push(' ');
                }
                prev_upper = u;
            }
            Tok::Punct => {
                match t.as_str() {
                    "," => {
                        while out.ends_with(' ') {
                            out.pop();
                        }
                        out.push(',');
                        let inline_paren = parens.last().map(|p| !*p).unwrap_or(false);
                        if in_select_list && !inline_paren || (!inline_paren && matches!(prev_ctx(&toks, i).as_str(), "SET" | "BY")) {
                            nl(&mut out, base_indent + 1);
                        } else {
                            out.push(' ');
                        }
                    }
                    "(" => {
                        let next_is_select = toks.get(i + 1).map(|(_, x)| x.eq_ignore_ascii_case("SELECT") || x.eq_ignore_ascii_case("WITH")).unwrap_or(false);
                        if out.ends_with(' ') && !prev_upper.is_empty() && !is_keyword(&prev_upper) {
                            out.pop();
                        }
                        out.push('(');
                        parens.push(next_is_select);
                        if next_is_select {
                            in_select_list = false;
                        }
                    }
                    ")" => {
                        while out.ends_with(' ') {
                            out.pop();
                        }
                        let was_sub = parens.pop().unwrap_or(false);
                        if was_sub {
                            nl(&mut out, base_indent - 1 + 0);
                        }
                        out.push_str(") ");
                    }
                    "." => {
                        while out.ends_with(' ') {
                            out.pop();
                        }
                        out.push('.');
                    }
                    ";" => {
                        while out.ends_with(' ') {
                            out.pop();
                        }
                        out.push_str(";\n");
                    }
                    _ => {
                        out.push_str(t);
                        out.push(' ');
                    }
                }
                prev_upper = t.clone();
            }
            Tok::Comment => {
                out.push_str(t.trim_end());
                if t.starts_with("--") || t.starts_with('#') {
                    nl(&mut out, indent);
                } else {
                    out.push(' ');
                }
            }
            _ => {
                if out.ends_with('.') {
                    out.push_str(t);
                } else {
                    out.push_str(t);
                }
                out.push(' ');
                prev_upper = t.to_ascii_uppercase();
            }
        }
        // remove space after '.' joins (a . b)
        if out.ends_with(". ") {
            out.pop();
        }
        i += 1;
    }
    let mut s = out.trim().to_string();
    while s.contains(" .") {
        s = s.replace(" .", ".");
    }
    s.replace("( ", "(")
}

fn prev_ctx(toks: &[(Tok, String)], i: usize) -> String {
    let mut depth = 0;
    for j in (0..i).rev() {
        let t = &toks[j].1;
        if t == ")" {
            depth += 1;
        } else if t == "(" {
            if depth == 0 {
                return "(".into();
            }
            depth -= 1;
        } else if depth == 0 && toks[j].0 == Tok::Word {
            let u = t.to_ascii_uppercase();
            if matches!(u.as_str(), "SET" | "BY" | "SELECT" | "VALUES" | "FROM" | "WHERE") {
                return u;
            }
        }
    }
    String::new()
}

/// Identifiers used after FROM/JOIN/UPDATE/INTO in a statement (for code completion).
pub fn referenced_tables(sql: &str) -> Vec<(String, Option<String>)> {
    let toks: Vec<(Tok, String)> = tokenize(sql)
        .into_iter()
        .filter(|(k, _, _)| *k != Tok::Space && *k != Tok::Comment)
        .map(|(k, s, e)| (k, sql[s..e].to_string()))
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let u = toks[i].1.to_ascii_uppercase();
        if matches!(u.as_str(), "FROM" | "JOIN" | "UPDATE" | "INTO") {
            let mut j = i + 1;
            loop {
                if j >= toks.len() {
                    break;
                }
                let (k, t) = &toks[j];
                if *k != Tok::Word && *k != Tok::QuotedIdent {
                    break;
                }
                let mut name = unquote(t);
                // schema.table
                if j + 2 < toks.len() && toks[j + 1].1 == "." {
                    name = unquote(&toks[j + 2].1);
                    j += 2;
                }
                let mut alias = None;
                let mut k2 = j + 1;
                if k2 < toks.len() && toks[k2].1.eq_ignore_ascii_case("AS") {
                    k2 += 1;
                }
                if k2 < toks.len() && (toks[k2].0 == Tok::Word || toks[k2].0 == Tok::QuotedIdent) && !is_keyword(&toks[k2].1) {
                    alias = Some(unquote(&toks[k2].1));
                    j = k2;
                }
                out.push((name, alias));
                if j + 1 < toks.len() && toks[j + 1].1 == "," {
                    j += 2;
                    continue;
                }
                break;
            }
            i = j;
        }
        i += 1;
    }
    out
}

pub fn unquote(s: &str) -> String {
    let s = s.trim();
    if s.len() >= 2 {
        let f = s.as_bytes()[0];
        let l = s.as_bytes()[s.len() - 1];
        if (f == b'`' && l == b'`') || (f == b'"' && l == b'"') || (f == b'[' && l == b']') {
            return s[1..s.len() - 1].to_string();
        }
    }
    s.to_string()
}

/// Expand `%Y %m %d %H %M %S` in file name patterns.
pub fn expand_pattern(p: &str) -> String {
    let now = chrono::Local::now();
    p.replace("%Y", &now.format("%Y").to_string())
        .replace("%m", &now.format("%m").to_string())
        .replace("%d", &now.format("%d").to_string())
        .replace("%H", &now.format("%H").to_string())
        .replace("%M", &now.format("%M").to_string())
        .replace("%S", &now.format("%S").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_basic() {
        let s = split_statements("select 1; select ';'; -- c;\nselect \"a;b\"");
        assert_eq!(s.len(), 3);
        assert_eq!(s[1].sql, "select ';'");
    }
    #[test]
    fn split_delimiter() {
        let s = split_statements("DELIMITER $$\nCREATE PROCEDURE p() BEGIN SELECT 1; SELECT 2; END$$\nDELIMITER ;\nSELECT 3;");
        assert_eq!(s.len(), 2, "{:?}", s);
        assert!(s[0].sql.ends_with("END"));
    }
    #[test]
    fn split_blocks() {
        let s = split_statements("CREATE TRIGGER t AFTER INSERT ON a BEGIN UPDATE b SET x=1; INSERT INTO c VALUES(CASE WHEN 1 THEN 2 END); END; SELECT 1;");
        assert_eq!(s.len(), 2, "{:?}", s);
        let s = split_statements("CREATE FUNCTION f() RETURNS int AS $$ BEGIN RETURN 1; END; $$ LANGUAGE plpgsql; SELECT 2");
        assert_eq!(s.len(), 2, "{:?}", s);
    }
    #[test]
    fn beautify_works() {
        let b = beautify("select a,b from t left join u on u.id=t.id where a=1 and b=2 order by a", true);
        assert!(b.contains("\nFROM t"), "{}", b);
        assert!(b.contains("LEFT JOIN"), "{}", b);
        let m = minify("select  a ,\n b -- x\n from t");
        assert_eq!(m, "select a, b from t");
    }
    #[test]
    fn tables() {
        let t = referenced_tables("select * from `users` u join orders as o on o.uid=u.id");
        assert_eq!(t[0], ("users".to_string(), Some("u".to_string())));
        assert_eq!(t[1], ("orders".to_string(), Some("o".to_string())));
    }
}
