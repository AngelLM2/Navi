//! A real browser, on a small site made here: `cargo test -p navi-browser --test site -- --ignored`.

use std::sync::{Arc, Mutex};

use navi_browser::{Pages, find};
use navi_core::tools::internet::Internet;
use navi_core::tools::{ToolOutput, ToolSource};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const HOME: &str = r#"<!doctype html><html lang="pt"><meta charset="utf-8"><title>Loja de teste</title>
<style>#aviso{position:fixed;inset:0;background:#fffc}#baixo{margin-top:3000px}</style>
<h1>Notebooks</h1><p>Entrega em <b>Recife</b> em 2 dias.</p>
<form action="/busca"><input type="search" name="q" aria-label="Buscar produtos"><button>Buscar</button></form>
<form action="/enviar" id="f"><label>Nome <input name="nome" value="antigo"></label>
<label>Senha <input type="password" name="senha"></label>
<label>Cor <select name="cor"><option>Azul<option>Preto fosco</select></label>
<label><input type="checkbox" name="novas"> Quero novidades</label>
<button>Enviar pedido</button></form>
<a href="/outra" target="_blank">Continuar lendo</a>
<button onclick="document.title = confirm('Apagar tudo?') ? 'apagou' : 'ficou'">Limpar</button>
<button onclick="this.textContent = 'Excluir conta'">Mudar</button>
<div tabindex="0" onclick="document.title='cartão'"><span>Cartão clicável</span></div>
<button id="baixo" onclick="alert('Lá embaixo'); document.title='baixo'">Fim da página</button>
<iframe src="/quadro" title="quadro"></iframe>"#;

async fn site(asked: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("its address"));
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let asked = asked.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0; 16_384];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                let body = match path.split('?').next().unwrap_or("/") {
                    "/" => HOME.to_owned(),
                    "/quadro" => "<p>Dentro do quadro</p><button>Botão do quadro</button>".to_owned(),
                    "/outra" => "<title>Outra</title><h2>Página nova</h2><a href='/'>Início</a>".to_owned(),
                    "/coberta" => "<title>Coberta</title><button onclick=\"document.title='passou'\">Por baixo</button><div role=dialog style='position:fixed;inset:0;background:#fff'>Aceita cookies? <button onclick='this.parentNode.remove()'>Recusar</button></div>".to_owned(),
                    other => format!("<title>Recebido</title><p>Recebi {other}</p>"),
                };
                if path != "/favicon.ico" {
                    asked.lock().expect("asked").push(path);
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(format!("{head}{body}").as_bytes()).await;
            });
        }
    });
    address
}

/// As Navi does it: judged first, then done.
async fn does(pages: &Pages, name: &str, arguments: Value) -> (Option<String>, ToolOutput) {
    let Value::Object(arguments) = arguments else { unreachable!() };
    let danger = pages.danger(name, &arguments).await;
    (danger, pages.call(name, arguments).await)
}

/// The number of what has `name`, in the last reading.
fn number(read: &ToolOutput, name: &str) -> usize {
    let line = read.text.lines().find(|line| line.contains(name)).unwrap_or_else(|| panic!("{name}: {}", read.text));
    let before = &line[..line.find(name).expect("it is there")];
    let from = before.rfind('[').expect("a number") + 1;
    line[from..].split(']').next().and_then(|number| number.parse().ok()).expect("a number")
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "it opens the browser of this computer"]
async fn does_things_on_a_site() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let home = site(asked.clone()).await;
    let folder = tempfile::tempdir().expect("a folder");
    let internet = Arc::new(Internet::default());
    let found = find().expect("a browser");
    println!("with {found:?}");
    let pages = Pages::with(Some(found), folder.path().join("perfil"), internet.clone(), true);

    let (_, nothing) = does(&pages, "read_page", json!({})).await;
    assert!(nothing.failed, "nothing is open yet");
    let (danger, _) = does(&pages, "open_page", json!({"address": "file:///etc/passwd"})).await;
    assert!(danger.is_some());

    internet.heard(&home);
    let (danger, read) = does(&pages, "open_page", json!({"address": home})).await;
    println!("{}", read.text);
    assert!(danger.is_none() && !read.failed, "{danger:?} {}", read.text);
    for written in [
        "Loja de teste",
        "## Notebooks",
        "Entrega em Recife em 2 dias.",
        "\"Nome\" (filled)",
        "Azul | Preto fosco",
        "Cartão clicável",
        "Dentro do quadro",
    ] {
        assert!(read.text.contains(written), "{written}");
    }

    // The fields of the form, and the ones only the person fills.
    let (danger, _) =
        does(&pages, "write_on_page", json!({"element": number(&read, "\"Nome\""), "text": "Maria José"})).await;
    assert!(danger.is_some_and(|why| why.contains("127.0.0.1")), "the first time on a site");
    let again = json!({"element": number(&read, "\"Nome\""), "text": "Maria José"});
    let (danger, _) = does(&pages, "write_on_page", again).await;
    assert!(danger.is_none(), "and only the first");
    let (_, refused) =
        does(&pages, "write_on_page", json!({"element": number(&read, "\"Senha\""), "text": "1234"})).await;
    assert!(refused.failed && refused.text.contains("only the person"), "{}", refused.text);
    let (_, chosen) =
        does(&pages, "choose_on_page", json!({"element": number(&read, "\"Cor\""), "option": "preto"})).await;
    assert!(!chosen.failed && chosen.text.contains("= \"Preto fosco\""), "{}", chosen.text);
    let (_, ticked) = does(&pages, "click_on_page", json!({"element": number(&chosen, "Quero novidades\"")})).await;
    assert!(ticked.text.contains("(checked)"), "{}", ticked.text);
    assert!(ticked.text.contains("\"Nome\" = \"Maria José\""), "{}", ticked.text);
    let (danger, sent) = does(&pages, "click_on_page", json!({"element": number(&ticked, "Enviar pedido")})).await;
    assert!(danger.is_some_and(|why| why.contains("Enviar pedido")), "sending is asked about");
    assert!(sent.text.contains("Recebi /enviar"), "{}", sent.text);
    let form = asked.lock().expect("asked").iter().find(|path| path.starts_with("/enviar")).cloned().expect("it came");
    assert_eq!(form, "/enviar?nome=Maria+Jos%C3%A9&senha=&cor=Preto+fosco&novas=on");

    // Searching needs no question, a message does.
    let (_, back) = does(&pages, "move_on_page", json!({"action": "back"})).await;
    let search = json!({"element": number(&back, "\"Buscar produtos\""), "text": "ssd", "enter": true});
    let (danger, results) = does(&pages, "write_on_page", search).await;
    assert!(danger.is_none() && results.text.contains("Recebi /busca"), "{danger:?} {}", results.text);
    let (_, back) = does(&pages, "move_on_page", json!({"action": "back"})).await;

    // A tab the page opens is followed.
    let (danger, other) = does(&pages, "click_on_page", json!({"element": number(&back, "Continuar lendo")})).await;
    assert!(
        danger.is_none() && other.text.contains("## Página nova") && other.text.contains("Tab 1 of 0 to 1"),
        "{}",
        other.text
    );
    let (_, first) = does(&pages, "move_on_page", json!({"action": "tab", "tab": 0})).await;
    assert!(first.text.contains("Loja de teste"), "{}", first.text);

    // Questions over the page, and an alert.
    let (_, asks) = does(&pages, "click_on_page", json!({"element": number(&first, "\"Limpar\"")})).await;
    assert!(asks.text.contains("Apagar tudo?"), "{}", asks.text);
    let yes = json!({"action": "accept"});
    assert!(pages.danger("move_on_page", yes.as_object().expect("an object")).await.is_some(), "a yes is asked about");
    let (danger, _) = does(&pages, "move_on_page", json!({"action": "refuse"})).await;
    assert!(danger.is_none(), "saying no is safe");
    let (_, read) = does(&pages, "read_page", json!({})).await;
    assert!(read.text.contains("Page: ficou"), "{}", read.text);
    let (_, card) = does(&pages, "click_on_page", json!({"element": number(&read, "Cartão clicável")})).await;
    assert!(card.text.contains("Page: cartão"), "{}", card.text);
    let (_, low) = does(&pages, "click_on_page", json!({"element": number(&card, "Fim da página")})).await;
    assert!(low.text.contains("The page said: “Lá embaixo”") && low.text.contains("Page: baixo"), "{}", low.text);

    // A button that turned into another one is judged by what it is now.
    let change = json!({"element": number(&low, "\"Mudar\"")});
    let (danger, _) = does(&pages, "click_on_page", change.clone()).await;
    assert!(danger.is_none());
    let (danger, _) = does(&pages, "click_on_page", change).await;
    assert!(danger.is_some_and(|why| why.contains("Excluir conta")));

    // Something over what is clicked is told, not clicked through.
    let covered = format!("{home}/coberta");
    internet.heard(&covered);
    let (_, read) = does(&pages, "open_page", json!({"address": covered})).await;
    let (_, blocked) = does(&pages, "click_on_page", json!({"element": number(&read, "Por baixo")})).await;
    assert!(blocked.failed && blocked.text.contains("Aceita cookies?"), "{}", blocked.text);
    let (_, clear) = does(&pages, "click_on_page", json!({"element": number(&read, "Recusar")})).await;
    let (_, done) = does(&pages, "click_on_page", json!({"element": number(&clear, "Por baixo")})).await;
    assert!(done.text.contains("Page: passou"), "{}", done.text);

    let (_, seen) = does(&pages, "look_at_page", json!({})).await;
    assert!(seen.pictures.first().is_some_and(|picture| picture.base64.len() > 1000), "{}", seen.text);
    pages.close().await;
    let (_, closed) = does(&pages, "read_page", json!({})).await;
    assert!(closed.failed);
}
