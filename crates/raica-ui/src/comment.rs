use std::ops::Range;

const LINE: &str = "--";
const OPEN: &str = "/*";
const CLOSE: &str = "*/";

pub(crate) struct Edit {
    pub range: Range<usize>,
    pub insert: String,
    pub selection: Range<usize>,
}

pub(crate) fn toggle_lines(text: &str, selection: Range<usize>) -> Edit {
    let start = line_start(text, selection.start);
    let last = if !selection.is_empty() && text[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        selection.end
    };
    let end = line_end(text, last);
    let lines: Vec<&str> = text[start..end].split('\n').collect();
    let all_blank = lines.iter().all(|line| line.trim().is_empty());
    let counts = |line: &&str| all_blank || !line.trim().is_empty();
    let uncomment = lines
        .iter()
        .filter(|line| counts(line))
        .all(|line| unindented(line).starts_with(LINE));
    let indent = lines
        .iter()
        .filter(|line| counts(line))
        .map(|line| line.len() - unindented(line).len())
        .min()
        .unwrap_or_default();

    let mut caret = selection.start - start;
    let mut changed = Vec::with_capacity(lines.len());
    for line in &lines {
        if !counts(line) {
            changed.push(line.to_string());
        } else if uncomment {
            let at = line.len() - unindented(line).len();
            let rest = &line[at + LINE.len()..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            let removed = line.len() - at - rest.len();
            if caret > at {
                caret -= removed.min(caret - at);
            }
            changed.push(format!("{}{rest}", &line[..at]));
        } else {
            let added = format!("{LINE} ");
            if caret >= indent {
                caret += added.len();
            }
            changed.push(format!("{}{added}{}", &line[..indent], &line[indent..]));
        }
    }
    let insert = changed.join("\n");
    let selection = if selection.is_empty() {
        let caret = start + caret.min(insert.len());
        caret..caret
    } else {
        start..start + insert.len()
    };
    Edit {
        range: start..end,
        insert,
        selection,
    }
}

pub(crate) fn toggle_block(text: &str, selection: Range<usize>) -> Option<Edit> {
    let range = if selection.is_empty() {
        let start = line_start(text, selection.start);
        let line = &text[start..line_end(text, selection.start)];
        let from = start + line.len() - line.trim_start().len();
        let to = start + line.trim_end().len();
        if from >= to {
            return None;
        }
        from..to
    } else {
        selection.clone()
    };
    let inner = &text[range.clone()];
    let trimmed = inner.trim();
    if let Some(body) = trimmed
        .strip_prefix(OPEN)
        .and_then(|rest| rest.strip_suffix(CLOSE))
        && !has_marker(body)
    {
        let lead = inner.len() - inner.trim_start().len();
        let tail = inner.len() - inner.trim_end().len();
        let body = unpadded(body);
        let insert = format!("{}{body}{}", &inner[..lead], &inner[inner.len() - tail..]);
        return Some(replacing(range, insert));
    }
    let before = text[..range.start].trim_end_matches(' ');
    let after = text[range.end..].trim_start_matches(' ');
    if before.ends_with(OPEN) && after.starts_with(CLOSE) && !has_marker(inner) {
        let outer = before.len() - OPEN.len()..text.len() - after.len() + CLOSE.len();
        return Some(replacing(outer, inner.to_string()));
    }
    if has_marker(inner) {
        return Some(toggle_lines(text, selection));
    }
    Some(replacing(range, format!("{OPEN} {inner} {CLOSE}")))
}

fn replacing(range: Range<usize>, insert: String) -> Edit {
    let selection = range.start..range.start + insert.len();
    Edit {
        range,
        insert,
        selection,
    }
}

fn unpadded(body: &str) -> &str {
    let body = body.strip_prefix(' ').unwrap_or(body);
    body.strip_suffix(' ').unwrap_or(body)
}

fn has_marker(text: &str) -> bool {
    text.contains(OPEN) || text.contains(CLOSE)
}

fn unindented(line: &str) -> &str {
    line.trim_start_matches([' ', '\t'])
}

fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |found| found + 1)
}

fn line_end(text: &str, offset: usize) -> usize {
    text[offset..]
        .find('\n')
        .map_or(text.len(), |found| offset + found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(edit: Edit, text: &str) -> (String, Range<usize>) {
        let mut result = text.to_string();
        result.replace_range(edit.range, &edit.insert);
        (result, edit.selection)
    }

    #[test]
    fn comments_and_uncomments_the_selected_lines() {
        let text = "select *\n  from t\n\n where a = 1\nlimit 5";
        let end = text.find("limit").unwrap();
        let (commented, selection) = run(toggle_lines(text, 0..end), text);
        assert_eq!(
            commented,
            "-- select *\n--   from t\n\n--  where a = 1\nlimit 5"
        );
        let (restored, _) = run(toggle_lines(&commented, selection), &commented);
        assert_eq!(restored, text);
    }

    #[test]
    fn keeps_the_caret_on_its_character() {
        let text = "a\n    select 1\nb";
        let caret = text.find("lect").unwrap();
        let (commented, selection) = run(toggle_lines(text, caret..caret), text);
        assert_eq!(commented, "a\n    -- select 1\nb");
        assert_eq!(&commented[selection.start..selection.start + 4], "lect");
        let (restored, selection) = run(toggle_lines(&commented, selection), &commented);
        assert_eq!(restored, text);
        assert_eq!(selection, caret..caret);
    }

    #[test]
    fn block_comment_wraps_and_unwraps() {
        let text = "select a, b from t";
        let start = text.find(", b").unwrap();
        let (wrapped, selection) = run(toggle_block(text, start..start + 3).unwrap(), text);
        assert_eq!(wrapped, "select a/* , b */ from t");
        let (restored, _) = run(toggle_block(&wrapped, selection).unwrap(), &wrapped);
        assert_eq!(restored, text);

        let inside = wrapped.find(", b").unwrap();
        let edit = toggle_block(&wrapped, inside..inside + 3).unwrap();
        assert_eq!(run(edit, &wrapped).0, text);
    }

    #[test]
    fn block_comment_without_a_selection_takes_the_line() {
        let text = "x\n  delete from t\ny";
        let (wrapped, _) = run(toggle_block(text, 5..5).unwrap(), text);
        assert_eq!(wrapped, "x\n  /* delete from t */\ny");
        assert!(toggle_block("a\n\nb", 2..2).is_none());
    }

    #[test]
    fn block_comment_never_ends_early_inside_an_existing_comment() {
        let text = "delete from t /* all */ where id = 1";
        let (commented, _) = run(toggle_block(text, 0..text.len()).unwrap(), text);
        assert_eq!(commented, format!("-- {text}"));
    }
}
