# Navi

Um assistente numa janela flutuante do Windows: aperte o atalho, pergunte, volte ao que estava fazendo.
Feito em Rust, com a IA que você escolher.

**Estado: 3.0.0-alpha.1.** Refeito do zero. O Navi 2, em Python, está em [`legacy/`](legacy/).

## O que já faz

- Abre e some com `Ctrl+Shift+Space` (dá para trocar), sempre por cima, no monitor em que você está
- Conversa com Claude, OpenAI, Gemini ou Ollama, com a resposta chegando aos poucos
- Mostra código com botão de copiar, listas, tabelas e links
- Guarda a chave de API no Gerenciador de Credenciais do Windows, nunca em arquivo
- Veste os nove rices do [Ricing Manager](https://github.com/AngelLM2/RicingManagerWindows)

## O que vem depois

1. Falar em vez de digitar, com transcrição no próprio computador
2. MCP: usar ferramentas, com busca entre elas e permissão por risco
3. Ver o app aberto e o texto selecionado
4. Usar o mouse e o teclado

## Compilar

Precisa do [Rust](https://rustup.rs) e, no Windows, das
[ferramentas de C++ do Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/).

```sh
cargo run --release            # abre o Navi
cargo test --workspace         # testes
cargo run -p navi-app --example preview -- prints   # desenha as telas em PNG, sem abrir nada
```

## Teclas

| Tecla | Faz |
|---|---|
| `Enter` / `Shift+Enter` | envia / pula linha |
| `Esc` | fecha os ajustes ou esconde a janela |
| `Ctrl+N` | nova conversa |
| `Ctrl+,` | ajustes |

## Ajustes em arquivo

`%APPDATA%\Navi\config\settings.toml`. Só por ele dá para usar outro endereço (LM Studio, OpenRouter, um proxy):

```toml
provider = "openai"

[endpoints]
openai = "http://localhost:1234/v1/"
```

## Por dentro

| Pasta | O que é |
|---|---|
| `crates/navi-core` | conversa, provedores, ajustes e cores; não conhece janela nem Windows |
| `crates/navi-app` | a janela; tudo o que depende do Windows está em `src/desktop.rs` |

## Licença

MIT. As fontes Onest, Familjen Grotesk e JetBrains Mono são OFL (textos em `crates/navi-app/ui/fonts`).
Interface feita com [Slint](https://slint.dev), pela licença royalty-free.
