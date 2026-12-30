//! An answer, cut into what the window can draw: headings, text (with bold, lists, links) and code.
//! The window's text element refuses a whole text over one mark it does not know, so what it lacks
//! (headings, quotes, tables, HTML) is dealt with here.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    /// Markdown, only with the marks the window knows.
    Text(String),
    /// Shown as it is: code, or a table.
    Code {
        language: String,
        text: String,
    },
}

/// Works on half an answer too: a code block still being written is already code.
pub fn blocks(answer: &str) -> Vec<Block> {
    let mut found = Vec::new();
    let mut text = String::new();
    let mut table = String::new();
    let mut code: Option<Fence> = None;
    let mut after_blank = false;

    for line in answer.lines() {
        if let Some(fence) = &mut code {
            if fence.closed_by(line) {
                found.extend(code.take().map(Fence::into_block));
            } else {
                fence.push(line);
            }
            continue;
        }
        let trimmed = line.trim_start();
        // The window puts no space between two paragraphs of one text: each is a block of its own. What
        // comes indented still belongs to the list above it.
        if after_blank && !trimmed.is_empty() && trimmed.len() == line.len() {
            close_text(&mut text, &mut found);
        }
        after_blank = trimmed.is_empty();
        if trimmed.starts_with('|') {
            close_text(&mut text, &mut found);
            push_line(&mut table, trimmed);
            continue;
        }
        close_table(&mut table, &mut found);
        if let Some(fence) = Fence::opened_by(line) {
            close_text(&mut text, &mut found);
            code = Some(fence);
        } else if let Some(heading) = heading(trimmed) {
            close_text(&mut text, &mut found);
            found.push(Block::Heading(heading));
        } else if !is_rule(trimmed) {
            push_line(&mut text, &known_marks(line));
        }
    }
    found.extend(code.map(Fence::into_block));
    close_table(&mut table, &mut found);
    close_text(&mut text, &mut found);
    found
}

struct Fence {
    mark: String,
    indent: usize,
    language: String,
    text: String,
}

impl Fence {
    fn opened_by(line: &str) -> Option<Self> {
        let trimmed = line.trim_start();
        let sign = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let length = trimmed.chars().take_while(|c| *c == sign).count();
        let rest = trimmed[length..].trim();
        // ```like this``` is code inside a line, not a block.
        (length >= 3 && !rest.contains('`')).then(|| Self {
            mark: trimmed[..length].to_owned(),
            indent: line.len() - trimmed.len(),
            language: rest.split_whitespace().next().unwrap_or_default().to_owned(),
            text: String::new(),
        })
    }

    fn closed_by(&self, line: &str) -> bool {
        let line = line.trim();
        line.starts_with(&self.mark) && line.chars().all(|c| self.mark.starts_with(c))
    }

    /// Code inside a list comes indented as the list is.
    fn push(&mut self, line: &str) {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        push_line(&mut self.text, &line[spaces.min(self.indent)..]);
    }

    fn into_block(self) -> Block {
        Block::Code { language: self.language, text: self.text }
    }
}

fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(line);
}

fn close_text(text: &mut String, found: &mut Vec<Block>) {
    let whole = std::mem::take(text);
    let whole = whole.trim_matches('\n').trim_end();
    if !whole.trim().is_empty() {
        found.push(Block::Text(whole.to_owned()));
    }
}

fn close_table(table: &mut String, found: &mut Vec<Block>) {
    if !table.is_empty() {
        found.push(Block::Code { language: String::new(), text: aligned(&std::mem::take(table)) });
    }
}

/// The cells of a table in columns, without the line of dashes.
fn aligned(table: &str) -> String {
    let rows: Vec<Vec<String>> = table
        .lines()
        .map(|row| row.trim().trim_matches('|').split('|').map(|cell| plain(cell.trim())).collect::<Vec<_>>())
        .filter(|cells| !cells.iter().all(|cell| !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':'))))
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|column| rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max().unwrap_or(0))
        .collect();
    let lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let cells: Vec<String> = row.iter().zip(&widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
            cells.join("  ").trim_end().to_owned()
        })
        .collect();
    lines.join("\n")
}

fn heading(line: &str) -> Option<String> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let rest = line.get(level..)?;
    ((1..=6).contains(&level) && rest.starts_with(' ')).then(|| plain(rest.trim().trim_end_matches('#').trim_end()))
}

/// A heading or a cell is drawn as plain text: its marks would show.
fn plain(text: &str) -> String {
    text.replace("**", "").replace('`', "")
}

fn is_rule(line: &str) -> bool {
    let line = line.trim_end();
    line.len() >= 3 && ['-', '*', '_'].iter().any(|sign| line.chars().all(|c| c == *sign))
}

/// The line without the marks the window refuses: a quote loses its `>`, an image becomes a link, and
/// a `<` outside code is a plain character, never HTML.
fn known_marks(line: &str) -> String {
    let mut rest = line;
    while let Some(quoted) = rest.trim_start().strip_prefix('>') {
        rest = quoted.strip_prefix(' ').unwrap_or(quoted);
    }
    let mut out = String::with_capacity(rest.len() + 4);
    let mut in_code = false;
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if !in_code => {
                out.push(c);
                out.extend(chars.next());
            }
            '`' => {
                in_code = !in_code;
                out.push(c);
            }
            '<' if !in_code => out.push_str("\\<"),
            '!' if !in_code && chars.peek() == Some(&'[') => {}
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Block {
        Block::Text(text.into())
    }

    fn code(language: &str, text: &str) -> Block {
        Block::Code { language: language.into(), text: text.into() }
    }

    #[test]
    fn cuts_headings_text_and_code() {
        let answer =
            "## O **plano**\n\nFaça *isto*:\n\n- um\n- dois\n\n```rust\nfn main() {}\n\nlet x = 1 < 2;\n```\nPronto.";
        assert_eq!(
            blocks(answer),
            [
                Block::Heading("O plano".into()),
                text("Faça *isto*:"),
                text("- um\n- dois"),
                code("rust", "fn main() {}\n\nlet x = 1 < 2;"),
                text("Pronto."),
            ]
        );
    }

    #[test]
    fn code_still_being_written_is_code() {
        assert_eq!(blocks("Veja:\n```py\nprint(1)"), [text("Veja:"), code("py", "print(1)")]);
        assert_eq!(blocks("```"), [code("", "")]);
    }

    #[test]
    fn a_longer_fence_holds_a_shorter_one() {
        assert_eq!(blocks("````md\n```\nx\n```\n````"), [code("md", "```\nx\n```")]);
    }

    #[test]
    fn code_in_a_list_loses_the_indent_of_the_list() {
        assert_eq!(blocks("1. Rode:\n   ```sh\n   ls\n     -la\n   ```"), [text("1. Rode:"), code("sh", "ls\n  -la")]);
    }

    #[test]
    fn a_table_becomes_columns() {
        assert_eq!(blocks("| Nome | Qtd |\n|:---|---:|\n| Maçã | 2 |"), [code("", "Nome  Qtd\nMaçã  2")]);
    }

    #[test]
    fn what_the_window_refuses_becomes_plain() {
        assert_eq!(
            blocks("> dito\n\n---\n![foto](http://a.b/c.png) e <b>x</b>, `a<b`"),
            [text("dito"), text("[foto](http://a.b/c.png) e \\<b>x\\</b>, `a<b`")]
        );
    }

    #[test]
    fn paragraphs_are_apart_and_a_list_keeps_what_is_in_it() {
        assert_eq!(
            blocks("1. um\n\n   ainda um\n2. dois\n\nDepois."),
            [text("1. um\n\n   ainda um\n2. dois"), text("Depois.")]
        );
    }

    #[test]
    fn nothing_is_no_block() {
        assert!(blocks("").is_empty());
        assert!(blocks("\n\n  \n").is_empty());
    }
}
