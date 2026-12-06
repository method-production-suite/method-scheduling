//! A table in what a tool or a person sent back (decisions 254 and 257): found in a CSV file
//! or in pasted text, with words around it, a fenced block or a Markdown table. It reads the
//! columns asked for and nothing else, and trusts none of it.

/// The largest answer read.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
/// The most rows read from an answer, and columns looked at.
pub const MAX_ROWS: usize = 20_000;
const MAX_FIELDS: usize = 64;

/// An answer's bytes as text, whatever its encoding. Refused, in words, when it is too big or
/// a spreadsheet file.
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_BYTES {
        return Err("That's too big to be an answer (more than 4 MB).".into());
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return Err(
            "That looks like a spreadsheet file. Save it as CSV, or copy its cells and paste them."
                .into(),
        );
    }
    Ok(method_csv::decode_text(bytes).to_string())
}

/// A column: the names it may have, lower case, and whether the table must have it. The first
/// column wanted is the key.
pub struct Column {
    pub names: &'static [&'static str],
    pub needed: bool,
}

/// One row: which line of the table (from 1), and a cell for each column wanted, empty when
/// the table hasn't got it.
pub struct Row {
    pub line: usize,
    pub cells: Vec<String>,
}

/// The rows of the last table in `bytes` with every needed column. `key` says whether a first
/// cell is a key, so talk after the last real row isn't read as rows. Refused, in words, when
/// there is no such table, or it is the list Method Schedule itself sent out.
pub fn read(
    bytes: &[u8],
    columns: &[Column],
    key: impl Fn(&str) -> bool,
    none: &str,
) -> Result<Vec<Row>, String> {
    let text = decode(bytes)?;
    let lines: Vec<&str> = text.lines().collect();
    let found = lines
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, l)| heading(l, columns).map(|h| (i, h)));
    let Some((at, (delimiter, places))) = found else {
        return Err(none.to_string());
    };
    let body = &lines[at + 1..];
    // The note's own example, with the tables it went out with after it.
    if body.iter().any(|l| l.trim() == "SCENES") {
        return Err(
            "That's the list Method Schedule made. Choose the answer that came back.".into(),
        );
    }
    // The table runs to a closing fence or the end.
    let end = body
        .iter()
        .position(|l| l.trim_start().starts_with("```"))
        .unwrap_or(body.len());
    let mut rows: Vec<Row> = Vec::new();
    for (i, l) in body[..end].iter().enumerate() {
        if rows.len() > MAX_ROWS {
            return Err(format!("It has more than {MAX_ROWS} rows."));
        }
        let cells = split(l, delimiter);
        // A blank line, or the rule under a Markdown table's heading.
        if cells
            .iter()
            .all(|c| c.is_empty() || c.bytes().all(|b| b == b'-' || b == b':'))
        {
            continue;
        }
        rows.push(Row {
            line: i + 1,
            cells: places
                .iter()
                .map(|p| p.and_then(|p| cells.get(p).cloned()).unwrap_or_default())
                .collect(),
        });
    }
    let last = rows
        .iter()
        .rposition(|r| r.cells.first().is_some_and(|c| key(c)))
        .map_or(0, |n| n + 1);
    rows.truncate(last);
    Ok(rows)
}

/// The delimiter and where each column is, when `line` is the heading of such a table.
fn heading(line: &str, columns: &[Column]) -> Option<(char, Vec<Option<usize>>)> {
    [',', '\t', ';', '|']
        .into_iter()
        .filter(|d| line.contains(*d))
        .find_map(|d| {
            let cells: Vec<String> = split(line, d)
                .iter()
                .map(|c| c.trim_matches(['*', '`', ' ']).to_ascii_lowercase())
                .collect();
            let places: Vec<Option<usize>> = columns
                .iter()
                .map(|c| cells.iter().position(|x| c.names.contains(&x.as_str())))
                .collect();
            let all = columns
                .iter()
                .zip(&places)
                .all(|(c, p)| !c.needed || p.is_some());
            all.then_some((d, places))
        })
}

/// One line's cells, trimmed. A Markdown row's outer bars are no cells.
fn split(line: &str, delimiter: char) -> Vec<String> {
    let line = if delimiter == '|' {
        let t = line.trim();
        let t = t.strip_prefix('|').unwrap_or(t);
        t.strip_suffix('|').unwrap_or(t)
    } else {
        line
    };
    method_csv::records(line, delimiter, '"', 1, MAX_FIELDS)
        .into_iter()
        .next()
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.trim().to_string())
        .collect()
}
