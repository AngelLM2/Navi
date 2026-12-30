//! Signing in to an MCP server on the web: its own page, in the person's browser, and back to Navi.
//! Navi never sees the password; what it gets is kept in the system's safe.

use std::time::Duration;

use async_trait::async_trait;
use rmcp::transport::AuthClient;
use rmcp::transport::auth::{
    AuthError, AuthorizationManager, AuthorizationRequest, CredentialStore, OAuthState, StoredCredentials,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::data::secrets;

const PATIENCE: Duration = Duration::from_secs(300);

/// A server's sign-in, in the system's safe.
struct Safe {
    server: String,
}

#[async_trait]
impl CredentialStore for Safe {
    async fn load(&self) -> Result<Option<StoredCredentials>, AuthError> {
        let Some(text) = secrets::sign_in(&self.server).map_err(refused)? else { return Ok(None) };
        serde_json::from_str(&text).map(Some).map_err(refused)
    }

    async fn save(&self, credentials: StoredCredentials) -> Result<(), AuthError> {
        let text = serde_json::to_string(&credentials).map_err(refused)?;
        secrets::save_sign_in(&self.server, &text).map_err(refused)
    }

    async fn clear(&self) -> Result<(), AuthError> {
        secrets::save_sign_in(&self.server, "").map_err(refused)
    }
}

fn refused(error: impl std::fmt::Display) -> AuthError {
    AuthError::CredentialStoreError(error.to_string())
}

async fn manager(server: &str, url: &str) -> Result<AuthorizationManager, AuthError> {
    let mut manager = AuthorizationManager::new(url).await?;
    manager.set_credential_store(Safe { server: server.to_owned() });
    Ok(manager)
}

/// The way to a server the person has signed in to.
pub(crate) async fn saved(server: &str, url: &str) -> Option<AuthClient<reqwest::Client>> {
    secrets::sign_in(server).ok()??;
    let mut manager = manager(server, url).await.ok()?;
    manager.initialize_from_store().await.ok()?.then(|| AuthClient::new(reqwest::Client::default(), manager))
}

/// Opens the server's sign-in page and waits for the person to come back from it.
pub async fn sign_in(server: &str, url: &str) -> Result<(), String> {
    let failed = |error: AuthError| format!("Não consegui entrar em {server}: {error}");
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|error| error.to_string())?;
    let here = format!("http://127.0.0.1:{}", listener.local_addr().map_err(|error| error.to_string())?.port());

    let mut state = OAuthState::Unauthorized(manager(server, url).await.map_err(failed)?);
    let request =
        AuthorizationRequest::new(format!("{here}/callback")).with_client_name("Navi").with_application_type("native");
    state.start_authorization(request).await.map_err(failed)?;
    let page = state.get_authorization_url().await.map_err(failed)?;
    if !page.starts_with("https://") && !page.starts_with("http://127.0.0.1") && !page.starts_with("http://localhost") {
        return Err(format!("{server} mandou para uma página de entrada sem https."));
    }
    open::that_detached(&page).map_err(|error| format!("Não consegui abrir o navegador: {error}"))?;

    let back = tokio::time::timeout(PATIENCE, wait_for_callback(&listener))
        .await
        .map_err(|_| "A entrada não terminou a tempo. Tente de novo.".to_owned())??;
    state.handle_callback_url(&format!("{here}{back}")).await.map_err(failed)
}

/// The path the browser comes back with: `/callback?code=...`.
async fn wait_for_callback(listener: &TcpListener) -> Result<String, String> {
    loop {
        let (socket, _) = listener.accept().await.map_err(|error| error.to_string())?;
        let mut socket = BufReader::new(socket);
        let mut line = String::new();
        // Something that connects and says nothing does not hold the person's turn.
        let read = tokio::time::timeout(Duration::from_secs(5), socket.read_line(&mut line)).await;
        if !matches!(read, Ok(Ok(1..=16_384))) {
            continue;
        }
        let path = line.strip_prefix("GET ").and_then(|rest| rest.split(' ').next()).unwrap_or_default().to_owned();
        let ours = path.starts_with("/callback?");
        let (status, text) = if ours {
            ("200 OK", "Pronto. Pode fechar esta página e voltar ao Navi.")
        } else {
            ("404 Not Found", "Nada aqui.")
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><title>Navi</title><body style=\"font:18px system-ui;margin:20vh auto;\
             max-width:24em;text-align:center\">{text}"
        );
        let answer = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
            page.len()
        );
        // The page is a courtesy: the sign-in goes on without it.
        let _ = socket.get_mut().write_all(answer.as_bytes()).await;
        let _ = socket.get_mut().shutdown().await;
        if ours {
            return Ok(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpStream;

    #[tokio::test]
    async fn only_the_callback_ends_the_wait() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("its address");
        let visits = tokio::spawn(async move {
            let mut said = Vec::new();
            for path in ["/favicon.ico", "/callback?code=a&state=b"] {
                let mut socket = TcpStream::connect(address).await.expect("connected");
                socket.write_all(format!("GET {path} HTTP/1.1\r\n\r\n").as_bytes()).await.expect("asked");
                let mut answer = String::new();
                // The rest of the request is not read, so the end may come as a reset.
                let _ = socket.read_to_string(&mut answer).await;
                said.push(answer);
            }
            said
        });
        assert_eq!(wait_for_callback(&listener).await.expect("the callback"), "/callback?code=a&state=b");
        let said = visits.await.expect("both");
        assert!(said[0].starts_with("HTTP/1.1 404"), "{said:?}");
    }
}
