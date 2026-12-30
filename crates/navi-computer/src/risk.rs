//! What the keyboard may do that cannot be taken back; the names of buttons and files are judged by
//! [`navi_core::tools::risk`].

use navi_core::tools::risk::{of_press, searches, short, words};

use crate::Focus;
use crate::keys::Key;

const ADDRESS_BARS: &[&str] =
    &["address and search bar", "barra de endereco e de pesquisa", "barra de endereco e pesquisa"];

/// Programs where a line of text runs something, the search of the Start menu among them.
const RUNNERS: &[&str] = &[
    "explorer",
    "searchhost",
    "searchapp",
    "searchui",
    "startmenuexperiencehost",
    "shellexperiencehost",
    "cmd",
    "powershell",
    "pwsh",
    "windowsterminal",
    "conhost",
    "openconsole",
    "wsl",
    "bash",
    "powertoys",
    "code",
    "cursor",
];

pub fn of_keys(keys: &[Key], focus: &Focus) -> Option<String> {
    let (last, with) = keys.split_last()?;
    let has = |key| with.contains(&key);
    let place = || short(&focus.window);
    match last {
        // Enter sends a message, runs a command, says yes to a dialog; with Shift or Alt too, in many places.
        Key::Enter if with.is_empty() && is_search(focus) => None,
        Key::Enter => Some(match of_button(focus) {
            Some(press) => press,
            None => format!("Vai apertar Enter em “{}”.", place()),
        }),
        Key::Space if with.is_empty() && !focus.takes_text => of_button(focus),
        Key::Delete if with.is_empty() && focus.takes_text => None,
        Key::Delete => Some(format!("Vai apertar Delete em “{}”.", place())),
        Key::Function(4) if has(Key::Alt) => Some(format!("Vai fechar “{}”.", place())),
        // Alt and a letter presses the button with that letter underlined.
        Key::Letter(letter) if has(Key::Alt) => {
            Some(format!("Vai apertar Alt+{} em “{}”.", letter.to_uppercase(), place()))
        }
        Key::Letter('d') if has(Key::Ctrl) => Some(format!("Vai apertar Ctrl+D em “{}”, que pode apagar.", place())),
        // Outside a text, a letter alone is a shortcut or the answer to a dialog.
        Key::Letter(letter) if !focus.takes_text && !has(Key::Ctrl) && !has(Key::Win) => {
            Some(format!("Vai apertar a tecla “{letter}” em “{}”, fora de um campo de texto.", place()))
        }
        _ => None,
    }
}

/// Typing. A new line may send or run what came before it, and a tab goes on to the next field.
pub fn of_text(text: &str, focus: &Focus) -> Option<String> {
    if !focus.known {
        return Some(format!("Vai digitar em “{}”, sem conseguir ver em que campo.", short(&focus.window)));
    }
    if !focus.takes_text {
        return Some(format!("Vai digitar em “{}”, fora de um campo de texto.", short(&focus.window)));
    }
    text.contains(['\n', '\r', '\t']).then(|| {
        format!(
            "Vai digitar mais de uma linha em “{}”, o que em alguns programas envia ou executa.",
            short(&focus.window)
        )
    })
}

fn of_button(focus: &Focus) -> Option<String> {
    if focus.takes_text { None } else { of_press(focus.known.then_some(focus.name.as_str())) }
}

fn is_search(focus: &Focus) -> bool {
    let name = words(&focus.name).collect::<Vec<_>>().join(" ");
    focus.known
        && focus.takes_text
        && !RUNNERS.contains(&focus.app.to_lowercase().as_str())
        && (searches(&focus.name) || ADDRESS_BARS.contains(&name.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focus(app: &str, name: &str, takes_text: bool) -> Focus {
        Focus {
            window: "Uma janela".into(),
            app: app.into(),
            name: name.into(),
            takes_text,
            known: true,
            ..Focus::default()
        }
    }

    #[test]
    fn enter_is_asked_about_unless_it_searches() {
        let enter = |focus: Focus| of_keys(&[Key::Enter], &focus).is_some();
        assert!(!enter(focus("chrome", "Pesquisar ou digitar endereço", true)));
        assert!(!enter(focus("msedge", "Address and search bar", true)));
        assert!(!enter(focus("WhatsApp", "Search input textbox", true)));
        assert!(enter(focus("WhatsApp", "Digite uma mensagem", true)));
        assert!(enter(focus("slack", "Message #find-a-job", true)));
        assert!(enter(focus("chrome", "Pesquisar", false)), "a button is not a search box");
        for app in ["SearchHost", "explorer", "cmd", "WindowsTerminal"] {
            assert!(enter(focus(app, "Search box", true)), "{app} runs what is typed");
        }
        assert!(enter(Focus { known: false, ..focus("chrome", "Search", true) }));
        for with in [Key::Shift, Key::Ctrl, Key::Alt] {
            assert!(of_keys(&[with, Key::Enter], &focus("chrome", "Search", true)).is_some(), "{with:?}+Enter");
        }
    }

    #[test]
    fn keys_that_press_buttons_or_lose_things_are_asked_about() {
        let button = focus("outlook", "Enviar", false);
        let text = focus("outlook", "Enviar mensagem", true);
        let asked = |keys: &[Key], focus: &Focus| of_keys(keys, focus).is_some();
        assert!(asked(&[Key::Space], &button) && !asked(&[Key::Space], &text));
        assert!(asked(&[Key::Delete], &button) && !asked(&[Key::Delete], &text));
        assert!(asked(&[Key::Shift, Key::Delete], &text));
        assert!(asked(&[Key::Alt, Key::Letter('s')], &text));
        assert!(asked(&[Key::Alt, Key::Function(4)], &text));
        assert!(asked(&[Key::Letter('s')], &button) && !asked(&[Key::Letter('s')], &text));
        assert!(asked(&[Key::Ctrl, Key::Letter('d')], &button));
        assert!(!asked(&[Key::Ctrl, Key::Letter('s')], &button));
        assert!(!asked(&[Key::Alt, Key::Tab], &button) && !asked(&[Key::Down], &button));
    }

    #[test]
    fn a_new_line_may_run_what_came_before() {
        let text = focus("notepad", "Editor de texto", true);
        assert!(of_text("uma linha só", &text).is_none());
        for several in ["cmd /c x\n", "a\rb", "a\tb"] {
            assert!(of_text(several, &text).is_some(), "{several:?}");
        }
        assert!(of_text("s", &focus("x", "Sim", false)).is_some(), "outside a text, letters are shortcuts");
        assert!(of_text("a", &Focus { known: false, ..text }).is_some());
    }
}
