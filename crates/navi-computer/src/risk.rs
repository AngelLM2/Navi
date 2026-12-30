//! What cannot be taken back is asked about each time, even when Navi may use the computer. This looks at
//! what is really there (the button's own name), not at what the model says it is.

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
    // to pay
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
    "subscribe",
    "doar",
    "donate",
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
    "sim",
    "yes",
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

/// Places where Enter only looks for something or goes somewhere.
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
    "endereco",
    "address",
    "url",
    "omnibox",
    "searchbox",
];

/// Pressing something called `name`.
pub fn of_press(name: &str) -> Option<String> {
    let serious = words(name).any(|word| SERIOUS.contains(&word.as_str()));
    serious.then(|| format!("Vai apertar “{}”.", short(name)))
}

pub fn of_keys(keys: &[Key], focus: &Focus) -> Option<String> {
    let (last, with) = keys.split_last()?;
    let ctrl = with.contains(&Key::Ctrl);
    match last {
        Key::Delete => Some(format!("Vai apertar Delete em “{}”.", short(&focus.window))),
        Key::Enter if ctrl => {
            Some(format!("Vai apertar Ctrl+Enter em “{}”, que costuma enviar.", short(&focus.window)))
        }
        // Enter sends a message, runs a command, says yes to a dialog.
        Key::Enter if with.is_empty() && !is_search(focus) => Some(match of_press(&focus.name) {
            Some(press) => press,
            None => format!("Vai apertar Enter em “{}”.", short(&focus.window)),
        }),
        Key::Space if with.is_empty() => of_press(&focus.name).filter(|_| !focus.takes_text),
        _ => None,
    }
}

/// Opening `what`: a program or a script that is a file, not an app of the Start menu.
pub fn of_open(what: &str) -> Option<String> {
    let what = what.trim().trim_matches('"');
    if what.starts_with("https://") || what.starts_with("http://") {
        return None;
    }
    let is_path = what.contains(['\\', '/']) || what.contains(':');
    // "x.exe:stream", "x.exe " and "x.exe." are all x.exe to Windows.
    let file = what.rsplit(['\\', '/']).next().unwrap_or(what);
    let runs = file.split(':').any(|part| {
        let part = part.trim_end_matches([' ', '.']);
        part.rsplit_once('.').is_some_and(|(_, end)| PROGRAMS.contains(&end.to_lowercase().as_str()))
    });
    (runs || (is_path && what.contains("://"))).then(|| format!("Vai abrir “{}”, que pode executar algo.", short(what)))
}

fn is_search(focus: &Focus) -> bool {
    focus.takes_text && words(&format!("{} {}", focus.name, focus.id)).any(|word| SEARCHES.contains(&word.as_str()))
}

fn words(text: &str) -> impl Iterator<Item = String> {
    let plain: String = text
        .to_lowercase()
        .chars()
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

    fn focus(name: &str, takes_text: bool) -> Focus {
        Focus { window: "WhatsApp".into(), name: name.into(), takes_text, ..Focus::default() }
    }

    #[test]
    fn serious_buttons_are_asked_about() {
        for name in ["Enviar", "Send now", "Excluir permanentemente", "Finalizar compra", "SIM", "Não, excluir"] {
            assert!(of_press(name).is_some(), "{name}");
        }
        for name in ["Abrir", "Próxima página", "Arquivo", "Remetente", "Postura", "Simples", "Pesquisar", ""] {
            assert!(of_press(name).is_none(), "{name}");
        }
    }

    #[test]
    fn enter_is_asked_about_unless_it_searches() {
        assert!(of_keys(&[Key::Enter], &focus("Digite uma mensagem", true)).is_some());
        assert!(of_keys(&[Key::Enter], &focus("", false)).is_some());
        assert!(of_keys(&[Key::Enter], &focus("Pesquisar ou digitar endereço", true)).is_none());
        assert!(of_keys(&[Key::Enter], &focus("Pesquisar", false)).is_some(), "a button is not a search box");
        assert!(of_keys(&[Key::Ctrl, Key::Enter], &focus("Search", true)).is_some());
        assert!(of_keys(&[Key::Shift, Key::Enter], &focus("Mensagem", true)).is_none());
        assert!(of_keys(&[Key::Delete], &focus("", false)).is_some());
        assert!(of_keys(&[Key::Space], &focus("Enviar", false)).is_some());
        assert!(of_keys(&[Key::Space], &focus("Enviar mensagem", true)).is_none());
        assert!(of_keys(&[Key::Ctrl, Key::Letter('s')], &focus("", false)).is_none());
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
