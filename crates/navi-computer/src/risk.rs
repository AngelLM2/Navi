//! What cannot be taken back is asked about each time, even when Navi may use the computer. This looks at
//! what is really there (the button's own name), not at what the model says it is. When it cannot tell,
//! it asks.

use crate::Focus;
use crate::keys::Key;

const SERIOUS: &[&str] = &[
    // to send and to show
    "enviar",
    "envie",
    "send",
    "responder",
    "reply",
    "encaminhar",
    "forward",
    "publicar",
    "publish",
    "postar",
    "post",
    "tweet",
    "tuitar",
    "compartilhar",
    "share",
    "convidar",
    "invite",
    "submit",
    "submeter",
    "ligar",
    "call",
    "comentar",
    "comment",
    "curtir",
    "like",
    "reagir",
    "upload",
    "votar",
    "vote",
    "push",
    "commit",
    // to lose
    "excluir",
    "apagar",
    "deletar",
    "delete",
    "remover",
    "remove",
    "descartar",
    "discard",
    "esvaziar",
    "empty",
    "erase",
    "limpar",
    "clear",
    "sobrescrever",
    "overwrite",
    "substituir",
    "replace",
    "formatar",
    "format",
    "redefinir",
    "reset",
    "encerrar",
    "desligar",
    "reiniciar",
    "restart",
    "shutdown",
    "lixeira",
    "trash",
    "recycle",
    "bloquear",
    "block",
    "desconectar",
    "disconnect",
    "logout",
    "revogar",
    "revoke",
    // to pay and to book
    "comprar",
    "compra",
    "buy",
    "purchase",
    "pagar",
    "pagamento",
    "pay",
    "checkout",
    "finalizar",
    "pedido",
    "order",
    "transferir",
    "transfer",
    "pix",
    "assinar",
    "assinatura",
    "subscribe",
    "subscription",
    "doar",
    "donate",
    "reservar",
    "book",
    "agendar",
    "schedule",
    // to agree and to let in
    "confirmar",
    "confirm",
    "aceitar",
    "aceito",
    "accept",
    "concordo",
    "concordar",
    "agree",
    "autorizar",
    "authorize",
    "permitir",
    "allow",
    "conceder",
    "grant",
    "instalar",
    "install",
    "desinstalar",
    "uninstall",
    "executar",
    "run",
    "merge",
    "deploy",
    "aprovar",
    "approve",
    "aplicar",
    "apply",
    "concluir",
    "finish",
    "continuar",
    "continue",
    "prosseguir",
    "proceed",
    "sim",
    "yes",
    "ok",
];

const PROGRAMS: &[&str] = &[
    "exe",
    "bat",
    "cmd",
    "com",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "msi",
    "msix",
    "appx",
    "msp",
    "scr",
    "pif",
    "cpl",
    "reg",
    "lnk",
    "url",
    "jar",
    "py",
    "pyw",
    "sh",
    "application",
    "appref-ms",
    "iso",
    "img",
    "vhd",
    "vhdx",
];

/// A box where Enter only looks for something: its name begins so. A name with one of these in the middle
/// may be anything ("Message #find-a-job").
const SEARCHES: &[&str] = &[
    "pesquisar",
    "pesquisa",
    "pesquise",
    "search",
    "buscar",
    "busca",
    "procurar",
    "localizar",
    "find",
    "filtrar",
    "filter",
];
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

/// Pressing something. `name` is what it is called now; nothing when that could not be known.
pub fn of_press(name: Option<&str>) -> Option<String> {
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Some("Vai clicar em algo que não tem nome. Veja na tela o que é.".to_owned());
    };
    let serious = words(name).any(|word| SERIOUS.contains(&word.as_str()));
    (serious || runs(name)).then(|| format!("Vai apertar “{}”.", short(name)))
}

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

/// Opening `what`: a program or a script that is a file, not an app of the Start menu.
pub fn of_open(what: &str) -> Option<String> {
    let what = what.trim().trim_matches('"');
    if what.starts_with("https://") || what.starts_with("http://") {
        return None;
    }
    let other_kind = what.contains("://");
    (runs(what) || other_kind).then(|| format!("Vai abrir “{}”, que pode executar algo.", short(what)))
}

/// Is it the name of a file that runs? "x.exe:stream", "x.exe " and "x.exe." are all x.exe to Windows.
fn runs(name: &str) -> bool {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    file.split(':').any(|part| {
        let part = part.trim_end_matches([' ', '.']);
        part.rsplit_once('.')
            .is_some_and(|(before, end)| !before.is_empty() && PROGRAMS.contains(&end.to_lowercase().as_str()))
    })
}

fn of_button(focus: &Focus) -> Option<String> {
    if focus.takes_text { None } else { of_press(focus.known.then_some(focus.name.as_str())) }
}

fn is_search(focus: &Focus) -> bool {
    let first = words(&focus.name).next().unwrap_or_default();
    let name = words(&focus.name).collect::<Vec<_>>().join(" ");
    focus.known
        && focus.takes_text
        && !RUNNERS.contains(&focus.app.to_lowercase().as_str())
        && (SEARCHES.contains(&first.as_str()) || ADDRESS_BARS.contains(&name.as_str()))
}

fn words(text: &str) -> impl Iterator<Item = String> {
    let plain: String = text
        .to_lowercase()
        .chars()
        // The letter underlined for Alt is marked with this.
        .filter(|c| *c != '&')
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' => 'a',
            'é' | 'ê' => 'e',
            'í' => 'i',
            'ó' | 'ô' | 'õ' => 'o',
            'ú' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    plain.split_whitespace().map(str::to_owned).collect::<Vec<_>>().into_iter()
}

fn short(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= 80 { text } else { text.chars().take(80).chain(['…']).collect() }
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
    fn serious_buttons_are_asked_about() {
        for name in [
            "Enviar",
            "Send now",
            "Excluir permanentemente",
            "Finalizar compra",
            "SIM",
            "Não, excluir",
            "OK",
            "&Sim",
            "Mover para a lixeira",
            "Approve",
            "Push origin",
            "Continuar",
            "Comentar",
            "setup.exe",
            "",
        ] {
            assert!(of_press(Some(name)).is_some(), "{name}");
        }
        assert!(of_press(None).is_some(), "what cannot be known is asked about");
        for name in [
            "Abrir",
            "Próxima página",
            "Arquivo",
            "Remetente",
            "Postura",
            "Simples",
            "Pesquisar",
            "nota.txt",
            "Sobre o .NET",
        ] {
            assert!(of_press(Some(name)).is_none(), "{name}");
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

    #[test]
    fn files_that_run_are_asked_about() {
        for what in [
            r"C:\x\setup.EXE",
            r"C:\x\a.bat ",
            "a.ps1",
            r"D:\foto.jpg.scr",
            "file://x/y.txt",
            "ms-settings://x",
            r"C:\a.exe:b",
        ] {
            assert!(of_open(what).is_some(), "{what}");
        }
        for what in
            ["Bloco de Notas", "https://site.com/setup.exe", r"C:\Users\eu\Documentos", r"C:\x\nota.txt", "Calculadora"]
        {
            assert!(of_open(what).is_none(), "{what}");
        }
    }
}
