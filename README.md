# Navi

Um assistente que mora no canto da sua tela. Chame pelo atalho ou pela voz, peça, e volte ao que estava fazendo: ele faz.
Serve para o dia a dia e para trabalhar nos seus projetos, de código ou não. Feito em Rust, com a IA que você escolher,
ou com várias.

**Estado: 3.0.0-alpha.3.** Refeito do zero em Rust. O Navi 2, em Python, continua no
[histórico](https://github.com/AngelLM2/Navi/tree/a1a0d58).

## O que faz

**Fica por perto**
- É um **mascote** onde você deixar, por cima das janelas ou não. Mostra num balão o que está fazendo e dorme quando é
  esquecido. Se preferir, é uma janela comum, ou some até ser chamado
- **Ouve**: segure `Ctrl+Shift+Space`, fale e solte. A transcrição é feita no seu computador
- **Atende por “Ei, Navi”**, se você quiser: vem desligado. Ele aprende como *você* chama, compara só o som, aqui no
  computador, e não guarda nada do que ouve
- **Lembra de você** e guarda as conversas em arquivos no seu computador, que dá para ver e apagar
- **Aprende quando você corrige**: “não, o total sempre na última linha” vira regra para as próximas vezes. Já chega
  sabendo o básico de 25 apps e sites e como fazer bem feito; o que você ensinar vence

**Lê com você, aumenta e mostra onde clicar** (sem gastar IA nas duas primeiras)
- **Ler comigo** (`Win+Alt+L`, ou “lê para mim”): lê em voz alta a página, o documento, a janela ou até o texto de uma foto,
  desce junto e marca cada palavra. Dá para pausar, voltar uma frase, pular e mudar a velocidade, nos botões, no teclado ou
  falando. A voz é a do Windows. As respostas do Navi continuam em silêncio; um botão em cada uma lê, se você quiser
- **Aumentar** (“aumenta isso”, “volta ao normal”): a letra da página ou do documento; nos outros programas, a Lupa do Windows
- **Mostrar onde clicar**: em vez de clicar por você, o mascote vai até o botão, diz o que fazer e espera, um passo de cada vez
- A janela do Navi acompanha o tamanho de texto do Windows, ou o que você escolher, e tem **alto contraste**

**Usa a sua IA**
- **Cole qualquer chave num campo só**: ele reconhece de quem é (Claude, OpenAI, Gemini, Groq, OpenRouter, Grok, DeepSeek,
  Mistral, Kimi e outras, 18 ao todo), testa só com a dona dela e escolhe os modelos. Também aceita o **endereço** de uma
  IA sua (LM Studio, um servidor do trabalho)
- **Grátis** (Gemini), no **seu computador** (Ollama) ou pelo **seu plano** do Claude ou do ChatGPT, com o Claude Code ou o
  Codex instalado. A tela diz o que cada um custa e o que faz com o que você envia
- **Escolhe o modelo sozinho**: um leve no dia a dia, um forte no que é difícil. `Ctrl+Enter` vai direto para o forte
- **Uma equipe**: ligue mais de uma IA e peça “o que o Gemini acha?” ou “faça o Claude e o GPT discutirem isto”
- **Mostra os limites** de cada plano e, quando um acaba, continua com outra IA, sozinho ou num clique

**Trabalha nos seus projetos** (`Ctrl+P`)
- Abra uma pasta: um site, um programa, um trabalho da faculdade. Peça, e uma IA lê e **mostra o plano**; com o seu sim, ela
  faz; o comando que você escolher confere; **outra IA revisa**; o que estiver errado é consertado antes de chegar em você
- **Dá para desfazer**, tudo ou arquivo por arquivo, com ou sem Git, mesmo se o computador desligar no meio. O que já
  estava lá nunca é apagado por engano, e o que não teria volta ele pergunta antes
- Vários trabalhos ao mesmo tempo, enquanto você conversa sobre outra coisa. Dois na mesma pasta não se atropelam: o segundo
  é feito numa cópia, e só entra quando você mandar

**Trabalha sozinho**
- **Usa o computador**: lê janelas, clica, digita e abre apps (desligado até você ligar)
- **Usa sites** numa janela própria do navegador que você tem, com um perfil separado, sem as suas contas
- **Repete tarefas**: faz a primeira, aprende o caminho e faz as outras sem gastar IA em cada uma. Se algo muda no meio,
  ele olha, conserta e segue de onde parou
- **Faz mapas** dos apps e sites que conhece, para achar tudo mais rápido na próxima vez
- **Rotinas** por nome (“começar o dia”) ou por horário (“seg a sex 08:30”, “a cada 30 min”), com o Navi aberto
- **Pesquisa na internet** com fontes, sem conta e sem chave, e salva planilhas
- **Ferramentas MCP**: cole o endereço, o comando ou o JSON do servidor
- **Habilidades** para pesquisar, comparar, escrever, resolver problemas e estudar; aceita outras em `SKILL.md`

E veste os nove rices do [Ricing Manager](https://github.com/AngelLM2/RicingManagerWindows).

## Quem manda é você

Em **Ajustes > Ferramentas** você escolhe quanto ele pergunta:

| | Ferramenta nova | Enviar, comprar, apagar |
|---|---|---|
| **Perguntar** (o padrão) | pergunta | pergunta toda vez |
| **Só o que é sério** | faz, se ela só lê; se pode mudar algo, pergunta | pergunta toda vez |
| **Nunca perguntar** | faz | faz |

Em **Nunca perguntar**, um erro da IA ou uma página mal-intencionada pode enviar, comprar ou apagar algo antes de você ver.
Um escudo vermelho na janela e um ponto vermelho no mascote lembram que está ligado; um clique no escudo desliga.

Em qualquer um deles:
- Senha, cartão e código, só você digita
- O atalho interrompe na hora o que ele faz na tela; `Esc` também, menos quando o navegador está na frente
- O que é sério é visto pelo nome real do botão, não pelo que a IA diz
- Tudo o que ele faz aparece na conversa
- Chaves ficam no Gerenciador de Credenciais do Windows. Na conta do seu plano você entra no programa do dono dela: o Navi
  não vê a senha

Perguntando, ele também confere endereços que não vieram de você nem de uma busca (um endereço pode levar dados embora) e o
que uma página tentar pôr na memória. Isso reduz o risco, não acaba com ele: fique olhando quando ele usar o computador. O
navegador do Navi aceita comandos de programas deste computador enquanto está aberto: não entre nele com contas importantes
se não confia em tudo que está instalado.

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
| `Ctrl+P` | projetos |
| `Ctrl+H` | conversas guardadas |
| `Esc` | recusa, para, fecha os ajustes ou volta a ser o mascote |
| `Ctrl+N` | nova conversa |
| `Ctrl+,` | ajustes |
| `Win+Alt+L` | lê em voz alta; de novo, pausa e continua. `Esc` para |

Os ajustes ficam em `%APPDATA%\Navi\config\settings.toml`, se preferir mexer pelo arquivo.

## Por dentro

| Pasta | O que é |
|---|---|
| `crates/navi-app` | a janela, o mascote e as telas |
| `crates/navi-core` | a IA, as ferramentas, os projetos, as permissões e o que fica guardado; não conhece janela nem Windows |
| `crates/navi-computer` | ver e usar as janelas do Windows, ler em voz alta |
| `crates/navi-browser` | usar sites no navegador da pessoa |
| `crates/navi-voice` | microfone, transcrição e o “Ei, Navi” |
| `scripts` | o que abre o Navi num Windows de verdade e confere, com vídeo |
| `docs` | [como tudo se encaixa](docs/ARQUITETURA.md) |

Quer mexer? Comece por [CONTRIBUTING.md](CONTRIBUTING.md).

## Licença

O Navi é [MIT](LICENSE), de [Angel](https://github.com/AngelLM2): pode usar, mudar e distribuir, mantendo o aviso de direitos.

O que vem de outras pessoas segue a licença delas:

| O quê | Licença |
|---|---|
| [Slint](https://slint.dev), que desenha a janela | Royalty-free 2.0, com o selo abaixo |
| Fontes Onest, Familjen Grotesk e JetBrains Mono | OFL 1.1, com os textos em [`crates/navi-app/ui/fonts`](crates/navi-app/ui/fonts) |
| Modelos de voz Cohere Transcribe 2, baixados só quando você pede | Apache 2.0 |
| Bibliotecas em Rust | MIT, Apache 2.0 e outras livres. Todas em Ajustes > Aparência > Licenças |

<a href="https://madewithslint.com"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Feito com Slint" width="200"></a>
