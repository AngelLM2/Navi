//! From navi-core's types to the window's.

use navi_core::ai::blocks::{Block, blocks};
use navi_core::ai::chat::{ChatError, Ending};
use navi_core::ai::conversation::{Part, ToolUse, UseState};
use navi_core::code::diff::{Kind, Line};
use navi_core::code::snapshot::{Changes, How, Left};
use navi_core::theme::{Color, HIGH_CONTRAST, RICES, Rice};
use slint::{Model, ModelRc, StyledText, VecModel};

use crate::ui::{BlockKind, BlockView, FileView, LineKind, LineView, Look, Remedy, RiceView, ToolState};

/// Code inside a text is drawn in the system's monospace font, which may be a typewriter's: from here on
/// it is the one the code blocks use.
pub fn use_code_font() {
    use slint::fontique_012::{fontique, shared_collection};
    let font = fontique::Blob::new(std::sync::Arc::new(include_bytes!("../ui/fonts/JetBrainsMono.ttf")));
    let mut fonts = shared_collection();
    let families: Vec<_> = fonts.register_fonts(font, None).into_iter().map(|(family, _)| family).collect();
    fonts.set_generic_families(fontique::GenericFamily::Monospace, families.into_iter());
}

/// In the words the model reads.
pub fn today() -> String {
    jiff::ZonedDateTime::now().strftime("%A, %B %-d, %Y").to_string()
}

/// When something happened, as people say it. `when` is in seconds since 1970.
pub fn when(when: u64) -> String {
    let now = jiff::ZonedDateTime::now();
    let Ok(then) = jiff::Timestamp::from_second(when as i64) else { return String::new() };
    let then = then.to_zoned_datetime(now.time_zone().clone());
    let ago = now.timestamp().as_second() - then.timestamp().as_second();
    let yesterday = now.date().yesterday().ok();
    match ago {
        ..60 => "agora".to_owned(),
        60..3600 => format!("há {} min", ago / 60),
        _ if then.date() == now.date() => then.strftime("%H:%M").to_string(),
        _ if Some(then.date()) == yesterday => "ontem".to_owned(),
        _ if then.year() == now.year() => then.strftime("%d/%m").to_string(),
        _ => then.strftime("%d/%m/%Y").to_string(),
    }
}

/// With a capital and a point: a reason, said by itself.
pub fn sentence(why: &str) -> String {
    let mut letters = why.trim().chars();
    let first: String = letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
    let whole = first + letters.as_str();
    if whole.is_empty() || whole.ends_with(['.', '!', '?', '…']) { whole } else { whole + "." }
}

/// "1×", "1,25×".
pub fn speed(times: f32) -> String {
    let times = format!("{times:.2}");
    format!("{}×", times.trim_end_matches('0').trim_end_matches('.').replace('.', ","))
}

/// A voice of the system, by its name and what it speaks: "Maria, português".
pub fn voice(name: &str, language: &str) -> String {
    let language = match language.split_once('-').unwrap_or((language, "")) {
        ("pt", "PT") => "português de Portugal",
        ("pt", _) => "português",
        ("en", _) => "inglês",
        ("es", _) => "espanhol",
        ("fr", _) => "francês",
        ("it", _) => "italiano",
        ("de", _) => "alemão",
        ("ja", _) => "japonês",
        _ => language,
    };
    if language.is_empty() { name.to_owned() } else { format!("{name}, {language}") }
}

/// When something comes back: "às 18:00", "amanhã às 9:00", "sexta às 9:00", "em 12/01".
pub fn until(when: i64) -> String {
    let now = jiff::ZonedDateTime::now();
    let Ok(then) = jiff::Timestamp::from_second(when) else { return String::new() };
    let then = then.to_zoned_datetime(now.time_zone().clone());
    let hour = then.strftime("%H:%M");
    let days = (then.date() - now.date()).get_days();
    match days {
        ..=0 => format!("às {hour}"),
        1 => format!("amanhã às {hour}"),
        2..=6 => {
            let names = ["segunda", "terça", "quarta", "quinta", "sexta", "sábado", "domingo"];
            format!("{} às {hour}", names[then.weekday().to_monday_zero_offset() as usize])
        }
        _ => then.strftime("em %d/%m").to_string(),
    }
}

/// "950", "12 mil", "3,4 milhões".
pub fn thousands(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => format!("{} mil", count / 1000),
        _ => format!("{} milhões", format!("{:.1}", count as f64 / 1e6).replace('.', ",")),
    }
}

fn color(Color(r, g, b): Color) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

pub fn look(rice: &Rice) -> Look {
    dressed(rice.look())
}

/// Black, white and yellow, whatever the rice.
pub fn high_contrast() -> Look {
    dressed(HIGH_CONTRAST)
}

fn dressed(look: navi_core::theme::Look) -> Look {
    Look {
        dark: look.dark,
        bg: color(look.background),
        panel: color(look.panel),
        line: color(look.line),
        ink: color(look.ink),
        dim: color(look.dim),
        accent: color(look.accent),
        on: color(look.on_accent),
        accent2: color(look.accent2),
        accent3: color(look.accent3),
        alert: color(look.alert),
    }
}

pub fn rices() -> ModelRc<RiceView> {
    let views = RICES.iter().map(|rice| {
        let look = look(rice);
        RiceView { id: rice.id.into(), name: rice.name.into(), bg: look.bg, line: look.line, accent: look.accent }
    });
    ModelRc::new(VecModel::from_iter(views))
}

/// An answer for a voice: without its marks, and without reading a program letter by letter.
pub fn read_aloud(text: &str) -> String {
    let mut in_code = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            if in_code {
                lines.push("Aqui há um trecho de código.".to_owned());
            }
        } else if !in_code {
            lines.push(spoken(line.trim_start().trim_start_matches(['#', '>', '-', '*', '+', ' '])));
        }
    }
    lines.join("\n")
}

/// Without the marks, for who hears the answer instead of seeing it.
pub fn spoken(text: &str) -> String {
    let mut said = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        // "[name](address)" is its name.
        if c == '['
            && let Some((name, after)) = rest[1..].split_once("](")
            && let Some((_, after)) = after.split_once(')')
            && !name.contains('\n')
        {
            said.push_str(&spoken(name));
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        match c {
            '*' | '`' => {}
            // Before a mark, it says that the mark is only a letter.
            '\\' if rest.starts_with(|next: char| next.is_ascii_punctuation()) => {
                said.extend(rest.chars().next());
                rest = &rest[1..];
            }
            c => said.push(c),
        }
    }
    said
}

fn block(block: Block) -> BlockView {
    let mut view = BlockView { kind: BlockKind::Text, ..BlockView::default() };
    match block {
        Block::Text(text) => {
            // A mark it does not know: the text as it came is better than none.
            view.styled = StyledText::from_markdown(&text).unwrap_or_else(|_| StyledText::from_plain_text(&text));
            view.plain = spoken(&text).into();
        }
        Block::Heading(text) => {
            view.kind = BlockKind::Heading;
            view.plain = text.into();
        }
        Block::Code { language, text } => {
            view.kind = BlockKind::Code;
            view.plain = text.into();
            view.language = language.into();
        }
    }
    view
}

fn tool(tool: &ToolUse) -> BlockView {
    BlockView {
        kind: BlockKind::Tool,
        plain: tool.title.as_str().into(),
        language: tool.server.as_str().into(),
        doing: tool.doing.as_str().into(),
        state: match tool.state {
            UseState::Running => ToolState::Running,
            UseState::Done => ToolState::Done,
            UseState::Failed => ToolState::Failed,
            UseState::Refused => ToolState::Refused,
        },
        ..BlockView::default()
    }
}

/// What another AI said, in one piece.
fn said(who: &str, text: &str) -> BlockView {
    let lines = blocks(text).into_iter().map(|block| match block {
        Block::Text(text) => text,
        Block::Heading(text) => format!("**{text}**"),
        Block::Code { text, .. } => text.lines().map(|line| format!("`{line}`")).collect::<Vec<_>>().join("\n\n"),
    });
    let text = lines.collect::<Vec<_>>().join("\n\n");
    BlockView {
        kind: BlockKind::Said,
        styled: StyledText::from_markdown(&text).unwrap_or_else(|_| StyledText::from_plain_text(&text)),
        plain: spoken(&text).into(),
        language: who.into(),
        ..BlockView::default()
    }
}

/// What some work changed; `at` is where it is in the answer.
fn changed(changes: &Changes, at: usize) -> BlockView {
    let files = changes.files.iter().map(|file| FileView {
        path: file.path.as_str().into(),
        how: {
            let how = match file.how {
                How::New => "novo",
                How::Edited => "",
                How::Deleted => "apagado",
            };
            // The rest is said when it changes what the button does.
            let more = if !file.kept {
                "sem desfazer"
            } else if file.left_out {
                "o Git ignora"
            } else {
                ""
            };
            [how, more].iter().filter(|word| !word.is_empty()).copied().collect::<Vec<_>>().join(", ").into()
        },
        added: file.added as i32,
        removed: file.removed as i32,
        undone: file.undone,
        kept: file.kept,
        readable: file.kept && !file.binary,
    });
    let count = changes.files.len();
    let said = match count {
        _ if changes.is_out() && !changes.waits => "Mudança desfeita".to_owned(),
        1 => "1 arquivo mudou".to_owned(),
        _ => format!("{count} arquivos mudaram"),
    };
    BlockView {
        kind: BlockKind::Changes,
        plain: said.into(),
        files: ModelRc::new(VecModel::from_iter(files)),
        part: at as i32,
        undone: changes.is_out(),
        waits: changes.waits,
        others: changes.others as i32,
        ..BlockView::default()
    }
}

/// Why some files stayed as they were, once for all those of the same reason.
pub fn left(left: &[Left]) -> String {
    let mut reasons: Vec<(&str, Vec<&str>)> = Vec::new();
    for Left { path, why } in left {
        match reasons.iter_mut().find(|(other, _)| other == why) {
            Some((_, paths)) => paths.push(path),
            None => reasons.push((why, vec![path])),
        }
    }
    let line = |(why, paths): &(&str, Vec<&str>)| {
        let more = paths.len().saturating_sub(3);
        let more = if more > 0 { format!(" e mais {more}") } else { String::new() };
        format!("{}{more}: {why}.", paths.iter().take(3).copied().collect::<Vec<_>>().join(", "))
    };
    reasons.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Past this, a file is better read in the person's own editor.
const MOST_LINES: usize = 300;

pub fn lines(all: &[Line]) -> ModelRc<LineView> {
    let line = |line: &Line| LineView {
        kind: match line.kind {
            Kind::Same => LineKind::Same,
            Kind::Added => LineKind::Added,
            Kind::Removed => LineKind::Removed,
            Kind::Gap => LineKind::Gap,
        },
        number: if line.number == 0 { String::new() } else { line.number.to_string() }.into(),
        // A tab is as wide as each font wants.
        text: line.text.replace('\t', "    ").into(),
    };
    let mut views: Vec<LineView> = all.iter().take(MOST_LINES).map(line).collect();
    if all.len() > MOST_LINES {
        let text = format!("e mais {} linhas", all.len() - MOST_LINES).into();
        views.push(LineView { kind: LineKind::Gap, number: "".into(), text });
    }
    ModelRc::new(VecModel::from(views))
}

/// Shows `answer` in `shown`, touching only the blocks that changed: while an answer grows, that is
/// the last one.
pub fn show_answer(answer: &[Part], shown: &VecModel<BlockView>) {
    let new: Vec<BlockView> = answer
        .iter()
        .enumerate()
        .flat_map(|(at, part)| match part {
            Part::Text(text) => blocks(text).into_iter().map(block).collect(),
            Part::Tool(used) => vec![tool(used)],
            Part::Said { who, text } => vec![said(who, text)],
            Part::Changed(changes) => vec![changed(changes, at)],
        })
        .collect();
    while shown.row_count() > new.len() {
        shown.remove(shown.row_count() - 1);
    }
    for (row, view) in new.into_iter().enumerate() {
        match shown.row_data(row) {
            None => shown.push(view),
            Some(old) if old != view => shown.set_row_data(row, view),
            Some(_) => {}
        }
    }
}

pub fn remedy(error: &ChatError) -> Remedy {
    match error {
        ChatError::Wait(_) if error.is_over() => Remedy::Settings,
        ChatError::NoKey(_)
        | ChatError::NoModel
        | ChatError::NoPlace
        | ChatError::BadKey(_)
        | ChatError::UnknownModel(_)
        | ChatError::FreeDayOver
        | ChatError::SignedOut(_)
        | ChatError::NoProgram(_)
        | ChatError::PlanOver { .. }
        | ChatError::NoCredit(_)
        | ChatError::Blind(_) => Remedy::Settings,
        ChatError::Busy
        | ChatError::ProviderDown(_)
        | ChatError::Offline(_)
        | ChatError::FreeMinuteOver
        | ChatError::Wait(_)
        | ChatError::OllamaOff
        | ChatError::Other(_) => Remedy::Retry,
    }
}

pub fn note(ending: Ending) -> &'static str {
    match ending {
        Ending::Whole => "",
        Ending::Cut => "A resposta chegou ao limite do modelo e parou aqui.",
        Ending::Filtered => "O provedor interrompeu esta resposta.",
        Ending::TooManyRounds => "Usei ferramentas demais sem chegar ao fim e parei. Quer que eu continue?",
        Ending::Stopped => "Parei: você apertou Esc.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_left_for_the_same_reason_are_told_once() {
        let one = |path: &str, why: &str| Left { path: path.into(), why: why.into() };
        let many: Vec<Left> = (0..5).map(|at| one(&format!("dist/{at}.js"), "o Git ignora")).collect();
        assert_eq!(left(&many), "dist/0.js, dist/1.js, dist/2.js e mais 2: o Git ignora.");
        assert_eq!(left(&[one("a", "x"), one("b", "y"), one("c", "x")]), "a, c: x.\nb: y.");
        assert_eq!(left(&[]), "");
    }

    #[test]
    fn numbers_are_said_as_people_say_them() {
        let said = [0, 999, 1000, 12_345, 3_400_000].map(thousands);
        assert_eq!(said, ["0", "999", "1 mil", "12 mil", "3,4 milhões"]);
        let now = jiff::ZonedDateTime::now().timestamp().as_second();
        assert!(until(now).starts_with("às "), "{}", until(now));
        assert!(until(now + 30 * 86_400).starts_with("em "));
    }

    #[test]
    fn an_answer_can_be_heard() {
        let heard =
            spoken("**Anker P30i**: veja o [Compara *Aqui*](https://a.b/c_(d)) por `R$ 187`.\n- 5 \\* 3 [nota]");
        assert_eq!(heard, "Anker P30i: veja o Compara Aqui) por R$ 187.\n- 5 * 3 [nota]");
    }

    #[test]
    fn everything_an_answer_may_have_is_drawn_with_its_marks() {
        let answer = "Um **forte**, um *leve*, `código` e [um link](https://a.b).\n\n1. um\n2. dois\n   - três\n\n\
                      > citação\n\n- [x] feito\n- a < b && c > d\n\nPreço: R$ 5 * 3_000, <b>x</b> &amp; ![foto](http://a.b/c.png)";
        for found in blocks(answer) {
            let Block::Text(text) = found else { panic!("only text: {found:?}") };
            StyledText::from_markdown(&text).unwrap_or_else(|error| panic!("{error}\n{text}"));
        }
    }

    #[test]
    fn a_voice_reads_the_words_and_not_the_marks() {
        let answer = "## Feira\n\n- **Pão**: veja [aqui](https://x.y)\n* Ovos\n```rust\nlet a = 1;\n```\n> Bom dia";
        let said = read_aloud(answer);
        assert_eq!(said, "Feira\n\nPão: veja aqui\nOvos\nAqui há um trecho de código.\nBom dia");
    }

    #[test]
    fn small_things_are_written_as_people_write_them() {
        assert_eq!((speed(1.0), speed(1.25), speed(0.5)), ("1×".into(), "1,25×".into(), "0,5×".into()));
        assert_eq!(sentence("não achei texto para ler aqui"), "Não achei texto para ler aqui.");
        assert_eq!((sentence("Pronto!"), sentence("")), ("Pronto!".into(), String::new()));
        assert_eq!(voice("Maria", "pt-BR"), "Maria, português");
        assert_eq!(voice("Letícia", ""), "Letícia");
    }

    #[test]
    fn a_growing_answer_changes_only_its_last_block() {
        let shown = VecModel::default();
        let show_answer = |text: &str, shown: &VecModel<BlockView>| show_answer(&[Part::Text(text.into())], shown);
        show_answer("Um.\n```\na", &shown);
        assert_eq!(shown.row_count(), 2);
        let first = shown.row_data(0);
        show_answer("Um.\n```\nab\n```\nDois.", &shown);
        assert_eq!(shown.row_count(), 3);
        assert_eq!(shown.row_data(0), first);
        assert_eq!(shown.row_data(1).expect("the code").plain, "ab");
        show_answer("", &shown);
        assert_eq!(shown.row_count(), 0);
    }
}
