# Navi

Um assistente numa janela flutuante do Windows: aperte o atalho, pergunte, volte ao que estava fazendo.
Feito em Rust, com a IA que você escolher.

**Estado: 3.0.0-alpha.1.** Refeito do zero. O Navi 2, em Python, está em [`legacy/`](legacy/).

## O que faz

- **Chama e some** com `Ctrl+Shift+Space` (dá para trocar), sempre por cima, no monitor em que você está
- **Conversa** com Claude, OpenAI, Gemini ou Ollama, com a resposta chegando aos poucos
- **Ouve**: segure o atalho, fale e solte. A transcrição é feita no seu computador
- **Usa ferramentas MCP**: cole o endereço, o comando ou o JSON do servidor. Com muitas ferramentas, a IA busca as que
  precisa em vez de carregar todas
- **Vê onde você está**: o texto selecionado e a janela vão junto da pergunta, se você marcar
- **Usa o computador**: lê janelas, clica, digita e abre apps (desligado até você ligar)
- **Veste os nove rices** do [Ricing Manager](https://github.com/AngelLM2/RicingManagerWindows)

## Quem manda é você

- Cada ferramenta pede antes de rodar. Você libera uma vez, ou sempre; se ela mudar numa atualização, pede de novo
- Ver a tela e usar o mouse e o teclado pedem de novo a cada conversa
- Enviar, apagar, pagar, confirmar, apertar Enter fora de uma busca e digitar várias linhas perguntam **toda vez**, pelo
  nome real do botão, não pelo que a IA diz. O que não dá para reconhecer também pergunta
- O que você aprova só vale naquela janela: se você trocar de janela, não é feito
- `Esc` ou o atalho param na hora. Campo de senha, a IA não preenche
- Chaves, variáveis e o que parece segredo num comando ou endereço ficam no Gerenciador de Credenciais do Windows

Isso reduz o risco, não acaba com ele: a IA pode errar, e uma página pode tentar enganá-la. Fique olhando quando ela usar
o computador.

## Compilar

Precisa do [Rust](https://rustup.rs), do [CMake](https://cmake.org/download/) (para a voz) e, no Windows, das
[ferramentas de C++ do Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/).
Sem voz, não precisa do CMake: `cargo build --release -p navi-app --no-default-features`.

```sh
cargo run --release            # abre o Navi
cargo test --workspace         # testes
cargo run -p navi-app --example preview -- prints   # desenha as telas em PNG, sem abrir nada
```

## Teclas

| Tecla | Faz |
|---|---|
| o atalho | toque: chama ou esconde. Segurado: ouve |
| `Enter` / `Shift+Enter` | envia / pula linha |
| `Esc` | recusa, para, fecha os ajustes ou esconde a janela |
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
| `crates/navi-core` | conversa, provedores, MCP, permissões, ajustes e cores; não conhece janela nem Windows |
| `crates/navi-voice` | microfone, modelos de voz e transcrição |
| `crates/navi-computer` | ver e usar o computador; o que é do Windows está em `src/windows.rs` |
| `crates/navi-app` | a janela |

## Licença

MIT. Os modelos de voz são o Cohere Transcribe 2 (Apache 2.0), baixados só quando você pede. As fontes Onest, Familjen Grotesk e JetBrains Mono são OFL (textos em `crates/navi-app/ui/fonts`).
Interface feita com [Slint](https://slint.dev), pela licença royalty-free.
