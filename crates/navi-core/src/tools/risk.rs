//! What cannot be taken back is asked about each time, whatever was allowed. This looks at what is really
//! there (the button's own name), not at what the model says it is. When it cannot tell, it asks.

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
    "contratar",
    "negocio",
    "obter",
    "resgatar",
    "sacar",
    "depositar",
    "deposit",
    "withdraw",
    "investir",
    "invest",
    "apostar",
    "bet",
    "bid",
    "lance",
    "cadastrar",
    "inscrever",
    "inscricao",
    "matricular",
    "register",
    "enroll",
    "claim",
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

/// Is it the name of a box that only looks for something?
pub fn searches(name: &str) -> bool {
    words(name).next().is_some_and(|first| SEARCHES.contains(&first.as_str()))
}

/// Pressing something. `name` is what it is called now; nothing when that could not be known.
pub fn of_press(name: Option<&str>) -> Option<String> {
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Some("Vai clicar em algo que não tem nome. Veja na tela o que é.".to_owned());
    };
    let serious = words(name).any(|word| SERIOUS.contains(&word.as_str()));
    (serious || runs(name)).then(|| format!("Vai apertar “{}”.", short(name)))
}

/// The same, saying where that is.
pub fn in_place(why: String, place: &str) -> String {
    let place = place.trim();
    if place.is_empty() || !why.ends_with("”.") {
        why
    } else {
        format!("{} em {}.", &why[..why.len() - 1], short(place))
    }
}

/// Opening `what`: a program or a script that is a file, not an app of the Start menu.
pub fn of_open(what: &str) -> Option<String> {
    let what = what.trim().trim_matches('"');
    // Only by looking at it, Windows tells another computer who the person is.
    if what.starts_with(r"\\") || what.starts_with("//") {
        return Some(format!("Vai abrir “{}”, que está em outro computador.", short(what)));
    }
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

/// Whole words, in small letters and without accents.
pub fn words(text: &str) -> impl Iterator<Item = String> {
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

/// For a sentence the person reads.
pub fn short(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= 80 { text } else { text.chars().take(80).chain(['…']).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let send = of_press(Some("Enviar")).expect("it is serious");
        assert_eq!(in_place(send.clone(), " Ana | WhatsApp "), "Vai apertar “Enviar” em Ana | WhatsApp.");
        assert_eq!(in_place(send.clone(), ""), send);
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
    fn files_that_run_are_asked_about() {
        for what in [
            r"C:\x\setup.EXE",
            r"C:\x\a.bat ",
            "a.ps1",
            r"D:\foto.jpg.scr",
            "file://x/y.txt",
            "ms-settings://x",
            r"C:\a.exe:b",
            r"\\evil.com\s\nota.txt",
            "//evil.com/s",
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
