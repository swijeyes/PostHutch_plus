//! Search query language (plan, Section 4 "Extras"; ADR-0055).
//!
//! `from:ann subject:"q3 plan" before:2026-01-31 is:unread budget` parses
//! into a [`SearchQuery`]. Free text and `from:`/`to:`/`subject:` values
//! become quoted FTS5 prefix phrases, so user text can never inject FTS
//! operators; dates and flags become plain SQL parameters. An unknown
//! `word:value` is searched as text. Input is bounded and control characters
//! are refused rather than stripped.

/// Longest accepted query, in bytes.
pub const MAX_QUERY_BYTES: usize = 512;
/// Most terms (text plus operators) in one query.
pub const MAX_TERMS: usize = 16;

/// A parsed query. Empty vectors and `None` mean "no constraint".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    /// Anywhere: subject, sender, recipients, body.
    pub text: Vec<String>,
    pub from: Vec<String>,
    /// To or Cc.
    pub to: Vec<String>,
    pub subject: Vec<String>,
    /// Unix seconds, exclusive upper bound (`before:` that day, UTC).
    pub before: Option<i64>,
    /// Unix seconds, inclusive lower bound (`since:` that day, `after:` the
    /// day after, UTC).
    pub since: Option<i64>,
    /// `is:read` / `is:unread`.
    pub seen: Option<bool>,
    /// `is:flagged` / `is:unflagged`.
    pub flagged: Option<bool>,
}

/// Why a query was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchError {
    TooLong,
    TooManyTerms,
    ControlCharacter,
    /// `before:`/`after:`/`since:` with something other than `YYYY-MM-DD`.
    BadDate(String),
    /// `is:` with something other than read/unread/flagged/unflagged.
    BadFlag(String),
}

impl std::fmt::Display for SearchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SearchError::TooLong => write!(f, "search is longer than {MAX_QUERY_BYTES} bytes"),
            SearchError::TooManyTerms => write!(f, "search has more than {MAX_TERMS} terms"),
            SearchError::ControlCharacter => write!(f, "search contains a control character"),
            SearchError::BadDate(v) => write!(f, "not a date (use YYYY-MM-DD): {v}"),
            SearchError::BadFlag(v) => {
                write!(
                    f,
                    "unknown is: value (read, unread, flagged, unflagged): {v}"
                )
            }
        }
    }
}

impl std::error::Error for SearchError {}

const SECONDS_PER_DAY: i64 = 86_400;

/// Parses a query typed into the search field.
///
/// # Errors
/// [`SearchError`] for over-long input, too many terms, control characters,
/// or a malformed date or `is:` value.
pub fn parse(input: &str) -> Result<SearchQuery, SearchError> {
    if input.len() > MAX_QUERY_BYTES {
        return Err(SearchError::TooLong);
    }
    if input.chars().any(char::is_control) {
        return Err(SearchError::ControlCharacter);
    }
    let tokens = tokenize(input);
    if tokens.len() > MAX_TERMS {
        return Err(SearchError::TooManyTerms);
    }
    let mut q = SearchQuery::default();
    for (op, value) in tokens {
        if value.is_empty() {
            continue;
        }
        match op.as_deref() {
            Some("from") => q.from.push(value),
            Some("to" | "cc") => q.to.push(value),
            Some("subject") => q.subject.push(value),
            Some("before") => q.before = Some(day_start(&value)?),
            Some("since") => q.since = Some(day_start(&value)?),
            Some("after") => q.since = Some(day_start(&value)? + SECONDS_PER_DAY),
            Some("is") => match value.to_ascii_lowercase().as_str() {
                "read" | "seen" => q.seen = Some(true),
                "unread" | "unseen" => q.seen = Some(false),
                "flagged" | "starred" => q.flagged = Some(true),
                "unflagged" => q.flagged = Some(false),
                _ => return Err(SearchError::BadFlag(value)),
            },
            Some(other) => q.text.push(format!("{other}:{value}")),
            None => q.text.push(value),
        }
    }
    Ok(q)
}

const OPERATORS: &[&str] = &[
    "from", "to", "cc", "subject", "before", "since", "after", "is",
];

/// Splits on whitespace outside double quotes. A token `op:value` with a
/// known operator becomes `(Some(op), value)`; quotes are removed.
fn tokenize(input: &str) -> Vec<(Option<String>, String)> {
    let mut raw: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in input.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    raw.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        raw.push(current);
    }
    raw.into_iter()
        .map(|token| {
            if let Some((op, value)) = token.split_once(':') {
                let op_lower = op.to_ascii_lowercase();
                if OPERATORS.contains(&op_lower.as_str()) {
                    return (Some(op_lower), unquote(value));
                }
                if !op.contains('"') && !op.is_empty() && op.chars().all(char::is_alphanumeric) {
                    // Unknown operator: searched as text, unquoted.
                    return (Some(op_lower), unquote(value));
                }
            }
            (None, unquote(&token))
        })
        .collect()
}

fn unquote(s: &str) -> String {
    s.replace('"', "").trim().to_owned()
}

/// Unix seconds of 00:00 UTC on a `YYYY-MM-DD` day.
fn day_start(value: &str) -> Result<i64, SearchError> {
    let bad = || SearchError::BadDate(value.to_owned());
    let mut parts = value.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return Err(bad());
    }
    let y: i64 = y.parse().map_err(|_| bad())?;
    let m: i64 = m.parse().map_err(|_| bad())?;
    let d: i64 = d.parse().map_err(|_| bad())?;
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return Err(bad());
    }
    Ok(days_from_civil(y, m, d) * SECONDS_PER_DAY)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm), for valid dates.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl SearchQuery {
    /// Whether nothing at all constrains the search.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self == &SearchQuery::default()
    }

    /// The FTS5 `MATCH` expression for the text parts, or `None` when the
    /// query has none (only dates/flags). Every value is a double-quoted
    /// phrase with its quotes doubled, followed by `*` (prefix match), so
    /// no user text is ever read as FTS syntax. Values without a letter or
    /// digit are skipped (they would be empty phrases).
    #[must_use]
    pub fn fts_expression(&self) -> Option<String> {
        let mut parts = Vec::new();
        let groups: [(&[String], &str); 4] = [
            (&self.text, ""),
            (&self.from, "sender : "),
            (&self.to, "recipients : "),
            (&self.subject, "subject : "),
        ];
        for (values, column) in groups {
            for v in values {
                if !v.chars().any(char::is_alphanumeric) {
                    continue;
                }
                parts.push(format!("{column}\"{}\"*", v.replace('"', "\"\"")));
            }
        }
        (!parts.is_empty()).then(|| parts.join(" AND "))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn operators_quotes_and_free_text() {
        let q = parse(r#"from:ann Subject:"q3 plan" budget to:bob@example.org is:unread"#).unwrap();
        assert_eq!(q.from, ["ann"]);
        assert_eq!(q.subject, ["q3 plan"]);
        assert_eq!(q.to, ["bob@example.org"]);
        assert_eq!(q.text, ["budget"]);
        assert_eq!(q.seen, Some(false));
        assert_eq!(
            q.fts_expression().unwrap(),
            r#""budget"* AND sender : "ann"* AND recipients : "bob@example.org"* AND subject : "q3 plan"*"#
        );
    }

    #[test]
    fn dates_are_utc_day_bounds() {
        let q = parse("before:2026-01-31 after:2025-12-31").unwrap();
        assert_eq!(q.before, Some(1_769_817_600)); // 2026-01-31T00:00Z
        assert_eq!(q.since, Some(1_767_225_600)); // 2026-01-01T00:00Z
        assert_eq!(parse("since:1970-01-01").unwrap().since, Some(0));
        assert_eq!(
            parse("since:2024-02-29").unwrap().since,
            Some(1_709_164_800)
        );
        for bad in [
            "before:2026-02-30",
            "before:26-01-01",
            "since:2026-1-1",
            "after:x",
            "before:2023-02-29",
        ] {
            assert!(matches!(parse(bad), Err(SearchError::BadDate(_))), "{bad}");
        }
        assert!(parse("since:").unwrap().is_empty());
        assert!(parse("").unwrap().is_empty());
        assert!(parse("   ").unwrap().fts_expression().is_none());
    }

    #[test]
    fn hostile_input_never_becomes_fts_syntax() {
        // FTS operators, column filters, NEAR, and stray quotes stay inside phrases.
        let q = parse(r#"a" OR body:x NEAR(y) "*" ^z -w"#).unwrap();
        let expr = q.fts_expression().unwrap();
        for part in expr.split(" AND ") {
            let column_free = part
                .strip_prefix("sender : ")
                .or_else(|| part.strip_prefix("recipients : "))
                .or_else(|| part.strip_prefix("subject : "))
                .unwrap_or(part);
            assert!(
                column_free.starts_with('"') && column_free.ends_with("\"*"),
                "{part}"
            );
            let inner = &column_free[1..column_free.len() - 2];
            assert!(!inner.replace("\"\"", "").contains('"'), "{part}");
        }
        // An unknown operator is text, not a column filter.
        assert_eq!(parse("body:x").unwrap().text, ["body:x"]);
        assert!(matches!(parse("is:deleted"), Err(SearchError::BadFlag(_))));
        assert_eq!(parse("a\u{0}b"), Err(SearchError::ControlCharacter));
        assert_eq!(parse("x\ny"), Err(SearchError::ControlCharacter));
        assert_eq!(
            parse(&"a".repeat(MAX_QUERY_BYTES + 1)),
            Err(SearchError::TooLong)
        );
        assert_eq!(
            parse(&"a ".repeat(MAX_TERMS + 1)),
            Err(SearchError::TooManyTerms)
        );
        // Punctuation-only values are skipped instead of making empty phrases.
        assert!(parse(r#"" " *** from:@"#)
            .unwrap()
            .fts_expression()
            .is_none());
    }
}
