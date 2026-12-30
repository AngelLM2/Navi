# Navi

Um assistente numa janela flutuante do Windows: aperte o atalho, pergunte, volte ao que estava fazendo.
Feito em Rust, com a IA que você escolher.

**Estado: 3.0.0-alpha.1.** Refeito do zero. O Navi 2, em Python, está em [`legacy/`](legacy/).

## O que faz

- **Começa sem complicação**: a primeira tela deixa escolher entre grátis (Gemini), a sua chave (Claude, OpenAI) ou o
  seu computador (Ollama), e diz quanto custa, se vê imagens e o que fazem com o que você envia
- **Chama e some** com `Ctrl+Shift+Space` (dá para trocar), sempre por cima, no monitor em que você está
- **Escolhe o modelo sozinho**: um leve responde no dia a dia e chama um forte no que é difícil. `Ctrl+Enter` vai direto
  para o forte. Se um passa do limite, o outro responde
- **Pesquisa na internet** com fontes, sem conta e sem chave (pela Exa e, se ela não responder, pela Parallel)
- **Usa sites** numa janela própria do navegador que você tem (Chrome, Edge, Brave, Vivaldi ou Opera), com um perfil
  separado, sem as suas contas
- **Lembra de você** e guarda as conversas, em arquivos no seu computador que dá para ver e apagar
- **Faz rotinas**: diga “começar o dia” e ele abre tudo de uma vez, sem gastar IA
- **Tem habilidades** para pesquisar, comparar, escrever, resolver problemas e estudar; aceita outras em `SKILL.md`
- **Ouve**: segure o atalho, fale e solte. A transcrição é feita no seu computador
- **Usa ferramentas MCP**: cole o endereço, o comando ou o JSON do servidor. Com muitas ferramentas, a IA busca as que
  precisa em vez de carregar todas
- **Vê onde você está**: o texto selecionado e a janela vão junto da pergunta, se você marcar
- **Usa o computador**: lê janelas, clica, digita e abre apps (desligado até você ligar)
- **Veste os nove rices** do [Ricing Manager](https://github.com/AngelLM2/RicingManagerWindows)

## Quem manda é você

- Cada ferramenta de MCP pede antes de rodar. Você libera uma vez, ou sempre; se ela mudar numa atualização, pede de novo.
  Pesquisar na internet, ler páginas públicas e guardar o que você contou não pedem, mas aparecem na conversa
- Ver a tela, usar o mouse e o teclado e usar um site pedem de novo a cada conversa
- Endereço que não veio de você, de uma busca ou de uma página lida não é aberto sem perguntar, porque um endereço pode
  levar dados embora. Senha, cartão e código, só você escreve
- Depois que algo de fora entrou na conversa, guardar na memória também pergunta. Rotina nova pergunta sempre
- Dá para responder falando: segure o atalho e diga “sim” ou “não”
- Enviar, apagar, pagar, confirmar, apertar Enter fora de uma busca e digitar várias linhas perguntam **toda vez**, pelo
  nome real do botão, não pelo que a IA diz. O que não dá para reconhecer também pergunta
- O que você aprova só vale naquela janela: se você trocar de janela, não é feito
- O atalho para na hora; `Esc` também, menos quando o navegador está na frente. Campo de senha, a IA não preenche
- Do que você digita num site, a IA só sabe que o campo foi preenchido. Num print da página, porém, o texto aparece
- Chaves, variáveis e o que parece segredo num comando ou endereço ficam no Gerenciador de Credenciais do Windows

Isso reduz o risco, não acaba com ele: a IA pode errar, e uma página pode tentar enganá-la. Fique olhando quando ela usar
o computador. O navegador do Navi aceita comandos de programas deste computador enquanto está aberto: não entre nele com
contas importantes se não confia em tudo que está instalado.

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
| `Ctrl+Enter` | envia direto para o modelo forte |
| `Ctrl+H` | conversas guardadas |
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
| `crates/navi-browser` | usar sites no navegador da pessoa, pelo protocolo DevTools |
| `.github/simulacao` | uma pessoa usando o Navi num Windows de verdade, com vídeo; só a IA é um roteiro |
| `crates/navi-app` | a janela |

## Licença

MIT. Os modelos de voz são o Cohere Transcribe 2 (Apache 2.0), baixados só quando você pede. As fontes Onest, Familjen Grotesk e JetBrains Mono são OFL (textos em `crates/navi-app/ui/fonts`).
Interface feita com [Slint](https://slint.dev), pela licença royalty-free.
