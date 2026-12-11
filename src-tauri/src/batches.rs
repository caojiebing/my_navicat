use crate::dataset::invalid;
use crate::model::Result;

#[derive(Clone, Copy)]
pub struct Batch<'a> {
    pub sql: &'a str,
    pub repeat: u16,
}

#[derive(Default)]
struct Lex {
    quote: u8,
    block: usize,
}

impl Lex {
    fn neutral(&self) -> bool {
        self.quote == 0 && self.block == 0
    }
}

pub fn sql_server(sql: &str) -> Result<Vec<Batch<'_>>> {
    let mut batches = Vec::new();
    let mut state = Lex::default();
    let mut begin = 0;
    let mut offset = 0;
    for line in sql.split_inclusive('\n') {
        if state.neutral() {
            let head = line.split_once("--").map_or(line, |(head, _)| head);
            let mut words = head.split_whitespace();
            if words
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case("GO"))
            {
                let repeat = words.next().map_or(Ok(1), str::parse::<u16>);
                let repeat = repeat
                    .ok()
                    .filter(|count| (1..=1000).contains(count))
                    .filter(|_| words.next().is_none())
                    .ok_or_else(|| invalid("GO 后可指定 1–1000 次重复执行"))?;
                push(&mut batches, &sql[begin..offset], repeat);
                offset += line.len();
                begin = offset;
                continue;
            }
        }
        scan_line(line.as_bytes(), &mut state, false, None, |_| {});
        offset += line.len();
    }
    push(&mut batches, &sql[begin..], 1);
    Ok(batches)
}

pub fn mysql(sql: &str) -> Result<Vec<Batch<'_>>> {
    if !sql.lines().any(|line| delimiter_command(line).is_some()) {
        return Ok(vec![Batch { sql, repeat: 1 }]);
    }
    let mut batches = Vec::new();
    let mut state = Lex::default();
    let mut delimiter = ";";
    let mut begin = 0;
    let mut offset = 0;
    for line in sql.split_inclusive('\n') {
        if state.neutral() {
            if let Some(tail) = delimiter_command(line) {
                if tail.is_empty()
                    || tail.len() > 16
                    || tail.contains(char::is_whitespace)
                    || tail.contains(['\\', '\'', '"', '\x60', '#'])
                {
                    return Err(invalid("DELIMITER 需要一个有效的分隔符"));
                }
                push(&mut batches, &sql[begin..offset], 1);
                delimiter = tail;
                offset += line.len();
                begin = offset;
                continue;
            }
        }
        scan_line(
            line.as_bytes(),
            &mut state,
            true,
            Some(delimiter.as_bytes()),
            |position| {
                let end = offset + position;
                push(&mut batches, &sql[begin..end], 1);
                begin = end + delimiter.len();
            },
        );
        offset += line.len();
    }
    push(&mut batches, &sql[begin..], 1);
    Ok(batches)
}

fn delimiter_command(line: &str) -> Option<&str> {
    let line = line.trim();
    let word = line.split_whitespace().next()?;
    word.eq_ignore_ascii_case("DELIMITER")
        .then(|| line[word.len()..].trim())
}

fn push<'a>(batches: &mut Vec<Batch<'a>>, sql: &'a str, repeat: u16) {
    let sql = sql.trim();
    if !sql.is_empty() {
        batches.push(Batch { sql, repeat });
    }
}

fn scan_line(
    bytes: &[u8],
    state: &mut Lex,
    mysql: bool,
    delimiter: Option<&[u8]>,
    mut split: impl FnMut(usize),
) {
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        let next = bytes.get(i + 1).copied();
        if state.block > 0 {
            match (ch, next) {
                (b'*', Some(b'/')) => {
                    state.block -= 1;
                    i += 1;
                }
                (b'/', Some(b'*')) if !mysql => {
                    state.block += 1;
                    i += 1;
                }
                _ => {}
            }
        } else if state.quote != 0 {
            if mysql && ch == b'\\' && state.quote != b'\x60' {
                i += 1;
            } else if ch == state.quote {
                if next == Some(ch) {
                    i += 1;
                } else {
                    state.quote = 0;
                }
            }
        } else if let Some(separator) =
            delimiter.filter(|separator| bytes[i..].starts_with(separator))
        {
            split(i);
            i += separator.len();
            continue;
        } else {
            match (ch, next) {
                (b'-', Some(b'-'))
                    if !mysql || bytes.get(i + 2).is_none_or(u8::is_ascii_whitespace) =>
                {
                    break
                }
                (b'#', _) if mysql => break,
                (b'/', Some(b'*')) => {
                    state.block = 1;
                    i += 1;
                }
                (b'\'' | b'"', _) => state.quote = ch,
                (b'\x60', _) if mysql => state.quote = ch,
                (b'[', _) if !mysql => state.quote = b']',
                _ => {}
            }
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_server_separates_only_go_commands_outside_sql() {
        let batches = sql_server(
            "SELECT 'a\nGO\nb';\n/* nested /*\nGO\n*/ comment */\nGO 2 -- repeat\nSELECT 3;",
        )
        .unwrap();
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0].repeat, 2);
        assert!(batches[0].sql.contains("a\nGO\nb"));
        assert_eq!(batches[1].sql, "SELECT 3;");
    }

    #[test]
    fn mysql_handles_routine_delimiter_and_quoted_suffix() {
        let batches = mysql("DELIMITER $$\nCREATE PROCEDURE p() BEGIN SELECT '$$'; SELECT 2; END$$\nDELIMITER ;\nCALL p();").unwrap();
        assert_eq!(batches.len(), 2);
        assert!(batches[0].sql.ends_with("END"));
        assert_eq!(batches[1].sql, "CALL p()");
    }
}
