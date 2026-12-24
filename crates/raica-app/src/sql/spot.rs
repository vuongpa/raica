use std::ops::Range;

use raica_domain::{Engine, Error, ErrorAt, sql::script_statements};

use super::plan::Segment;

#[derive(Debug, PartialEq, Eq)]
pub struct Spot {
    pub line: usize,
    pub underline: Option<Range<usize>>,
}

pub fn spot(script: &str, engine: Engine, segment: &Segment, failure: &Error) -> Option<Spot> {
    let written = segment.template.as_ref().unwrap_or(&segment.text);
    if !script.get(segment.start..)?.starts_with(written)
        || script_statements(written, engine.dialect()).len() > 1
    {
        return None;
    }
    let first = line_of(script, segment.start);
    Some(match failure {
        _ if segment.template.is_some() => Spot {
            line: first,
            underline: None,
        },
        Error::QueryAt {
            at: ErrorAt::Offset(offset),
            ..
        } => {
            let word = word_at(&segment.text, *offset);
            let underline = segment.start + word.start..segment.start + word.end;
            Spot {
                line: line_of(script, underline.start),
                underline: Some(underline),
            }
        }
        Error::QueryAt {
            at: ErrorAt::Line(line),
            ..
        } => Spot {
            line: first + (*line).min(segment.text.matches('\n').count()),
            underline: None,
        },
        _ => Spot {
            line: first,
            underline: None,
        },
    })
}

fn line_of(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count()
}

fn word_at(text: &str, offset: usize) -> Range<usize> {
    let part_of_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = offset.min(text.len());
    while !text.is_char_boundary(start) {
        start -= 1;
    }
    if start == text.len() {
        start = text.char_indices().next_back().map_or(0, |(last, _)| last);
    }
    let mut rest = text[start..].chars();
    let length = match rest.next() {
        Some(first) if part_of_word(first) => {
            first.len_utf8()
                + rest
                    .take_while(|c| part_of_word(*c))
                    .map(char::len_utf8)
                    .sum::<usize>()
        }
        Some(first) => first.len_utf8(),
        None => 0,
    };
    start..start + length
}

#[cfg(test)]
mod tests {
    use raica_domain::{Engine, Error, ErrorAt};

    use super::{Segment, Spot, spot};

    fn second(script: &str) -> Segment {
        let start = script.find("select *").unwrap();
        Segment {
            start,
            text: script[start..].to_string(),
            cut_before: None,
            template: None,
        }
    }

    fn at(at: ErrorAt) -> Error {
        Error::QueryAt {
            message: "no".into(),
            at,
        }
    }

    const SCRIPT: &str = "select 1;\n\nselect *\nfrom nowhere\nwhere a = 1";

    #[test]
    fn underlines_the_word_the_server_points_at() {
        let segment = second(SCRIPT);
        let offset = segment.text.find("nowhere").unwrap();
        let found = spot(
            SCRIPT,
            Engine::Postgres,
            &segment,
            &at(ErrorAt::Offset(offset)),
        )
        .unwrap();
        assert_eq!(found.line, 3);
        assert_eq!(&SCRIPT[found.underline.unwrap()], "nowhere");
    }

    #[test]
    fn the_end_of_the_statement_marks_its_last_character() {
        let segment = second(SCRIPT);
        let end = segment.text.len();
        let found = spot(
            SCRIPT,
            Engine::Postgres,
            &segment,
            &at(ErrorAt::Offset(end)),
        )
        .unwrap();
        assert_eq!(&SCRIPT[found.underline.unwrap()], "1");
    }

    #[test]
    fn a_line_number_counts_from_the_statement() {
        let segment = second(SCRIPT);
        let found = spot(SCRIPT, Engine::Postgres, &segment, &at(ErrorAt::Line(2))).unwrap();
        assert_eq!(
            found,
            Spot {
                line: 4,
                underline: None
            }
        );
    }

    #[test]
    fn an_edited_statement_is_left_unmarked() {
        let segment = second(SCRIPT);
        let edited = SCRIPT.replace("nowhere", "somewhere");
        assert_eq!(
            spot(&edited, Engine::Postgres, &segment, &at(ErrorAt::Offset(0))),
            None
        );
    }

    #[test]
    fn a_failure_among_several_statements_run_together_is_left_unmarked() {
        let script = "update cities set id = 1;\nupdate nowhere set id = 1";
        let together = Segment {
            start: 0,
            text: script.to_string(),
            cut_before: None,
            template: None,
        };
        let failure = at(ErrorAt::Offset("update ".len()));
        assert_eq!(spot(script, Engine::Postgres, &together, &failure), None);
    }
}
