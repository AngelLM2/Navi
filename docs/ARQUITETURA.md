# Por dentro do Navi

Esta página é para quem vai mexer no código. O que ele faz, para quem usa, está em [O-QUE-FAZ.md](O-QUE-FAZ.md).

Um workspace do Cargo com cinco partes. Cada uma só conhece as que estão abaixo dela.

```
navi-app         a janela, o mascote e o que cada clique faz (Slint)
  ├─ navi-voice      microfone, transcrição e o “Ei, Navi”, no próprio computador
  ├─ navi-computer   ver e usar as janelas do Windows, ler em voz alta
  ├─ navi-browser    usar sites, pelo protocolo DevTools
  └─ navi-core       a IA, as ferramentas, os projetos, as permissões e o que fica guardado
```

`navi-core` não conhece janela nem Windows: tudo nele pode ser testado em qualquer sistema.

## Onde procurar

| Quero mexer em… | Está em |
|---|---|
| uma empresa de IA: endereço, modelos, página da chave | uma linha da tabela em `navi-core/src/ai/companies.rs` |
| descobrir de quem é uma chave colada | `navi-core/src/ai/whose.rs`; a conversa com ela em `chat.rs` |
| usar o plano do Claude ou do ChatGPT | `navi-core/src/ai/program.rs`; limites em `limits.rs` |
| o laço “pensa, usa ferramenta, continua” | `navi-core/src/ai/agent.rs` |
| o que pergunta antes de fazer | `navi-core/src/ai/bench.rs`; o que é sério em `tools/risk.rs` |
| repetir uma tarefa para uma lista | `navi-core/src/ai/repeat.rs` |
| as IAs conversando entre si | `navi-core/src/ai/team.rs` |
| trabalhar num projeto: plano, fazer, conferir, revisar | `navi-core/src/code/job.rs` |
| o que mudou, desfazer, a cópia | `navi-core/src/code/snapshot.rs` |
| o que uma IA pode fazer numa pasta, e que comando é perigoso | `navi-core/src/code/files.rs`, `commands.rs` |
| o que o Navi já sabe quando chega | `navi-core/base/*.toml` |
| o que ele aprende quando é corrigido | `navi-core/src/data/lessons.rs` |
| o que a IA ouve no começo | `navi-core/src/ai/prompt.rs` |
| servidores MCP que o Navi usa | `navi-core/src/tools/mcp.rs` |
| as ferramentas do Navi para outro programa | `navi-core/src/tools/bridge.rs` |
| memória, rotinas, horários, mapas, ajustes, segredos | `navi-core/src/data/` |
| habilidades | `navi-core/skills/*.md` |
| ler janelas, clicar, digitar, aumentar, apontar | `navi-computer/src/worker.rs`; o Windows em `windows.rs` |
| as ferramentas de ler e aumentar que a IA chama | `navi-computer/src/access.rs` |
| ler em voz alta | `navi-computer/src/reading/`: quando a página desce em `mod.rs`, as frases em `text.rs`, o texto das janelas em `windows.rs`, as vozes em `voice.rs` |
| a barra da leitura, as marcas e os pedidos sem IA (“lê para mim”) | `navi-app/src/app/aloud.rs` e `ui/reading.slint` |
| o “Ei, Navi” | `navi-voice/src/name.rs` (o som), `attention.rs` (quando), `call.rs` (as palavras) |
| o mascote | `navi-app/src/app/pet.rs` e `ui/pet.slint`; as janelinhas que não tomam o teclado, em `aside.rs` |
| os atalhos do teclado | `navi-app/src/hotkey.rs` |
| várias conversas ao mesmo tempo | `navi-app/src/app/talk.rs` |
| as telas | `navi-app/ui/*.slint`; os ajustes em `ui/settings/` |
| cores | `navi-core/src/theme.rs` |

## O caminho de um pedido

1. A pessoa escreve ou fala. `navi-app` junta o que ela marcou (texto selecionado, janela) e chama `agent::answer`.
2. A IA responde com texto ou pede uma ferramenta. Por chave, o laço é do Navi. Por plano, quem pensa é o Claude Code ou
   o Codex, e ele alcança as ferramentas por uma ponte MCP local, aberta só durante aquela resposta e com senha própria.
3. Nos dois casos o pedido chega na mesma bancada (`bench.rs`). Ela olha o que vai mesmo acontecer (o nome real do botão, o
   endereço de verdade), compara com o que a pessoa escolheu em **Ajustes > Ferramentas** e pergunta, se for o caso.
4. O resultado volta para a IA, e o que aconteceu aparece na conversa.

`repeat` faz os passos sem voltar à IA em cada item. Se um não funciona, para, diz onde parou e a IA decide.

As mãos (`worker.rs`) fazem uma coisa de cada vez, numa linha de execução só delas. O que a própria pessoa pede no meio, como
aumentar a letra, não espera o que só está esperando: um botão que o mascote mostra ou algo que ainda vai aparecer.

## O caminho de um trabalho num projeto

1. `job.rs` manda a IA olhar a pasta, sem poder mudar nada, e devolver um plano. A pessoa diz sim ou não.
2. `snapshot.rs` guarda a pasta como ela está, num arquivo do Navi, sem tocar no Git de ninguém. Se outro trabalho já está
   nela, tudo acontece numa cópia.
3. A IA faz. Por chave, com as ferramentas de `files.rs`; por plano, o próprio Claude Code ou Codex, aberto na pasta.
4. O comando que a pessoa escolheu confere. Outra IA lê só o que mudou e diz se está bom. O que falhar volta para o passo 3,
   duas vezes no máximo.
5. O que mudou vira um cartão na conversa, com desfazer. Se o Navi fechar no meio, o cartão aparece na próxima vez.

## O caminho do “Ei, Navi”

O microfone só fica aberto se a pessoa ligou. `attention.rs` percebe quando alguém começa a falar e `name.rs` compara o
começo com as gravações dela, em milésimos de segundo. Só o que parece um chamado acorda o modelo de voz, que confirma e
escreve o pedido. O resto é jogado fora enquanto é ouvido. Com o computador bloqueado, ele não atende.

## O caminho da leitura em voz alta

`aloud.rs` pergunta em que janela a pessoa está, e `reading` a lê numa linha de execução própria, sem IA. `windows.rs` acha o
texto como fazem os leitores de tela (UI Automation), pula os menus e entrega um parágrafo de cada vez. Antes de falar, ele
olha um trecho maior para saber a língua: um título sozinho é curto demais. Quando a janela não
tem documento, lê o nome do que há nela; quando só há uma imagem, `picture.rs` pede ao Windows o texto da imagem.

A voz do Windows fala e diz em que palavra está: daí saem a marca e a hora de a página descer. Se a pessoa rolar a página,
ele a deixa em paz por alguns segundos. Se o mascote está em cima do texto, vai para o canto e volta no fim. Enquanto a voz
fala, o `Esc` é dela, e não da janela lida. O que foi lido não vai para a IA nem para a internet.

## O que fica guardado

Ajustes em `%APPDATA%\Navi\config`; o resto em `%LOCALAPPDATA%\Navi\data`, em arquivos que dá para ler e apagar:
`memoria.json`, `licoes.json` (o que aprendeu), `rotinas.json`, `lugares.json` (os mapas), `projetos.json`, `uso.json`,
`conversas/`, `trabalhos/` (como os arquivos eram, para desfazer; some com a conversa), `habilidades/` e
`voz/chamado.json` (a forma do som do seu “Ei, Navi”, não a gravação). Chaves ficam no Gerenciador de Credenciais do
Windows. Planilhas vão para `Documentos\Navi`.

## Testes

- `cargo test --workspace`: tudo que decide, com IA, mãos e programas de mentira. Eles falam o formato dos de verdade.
- `.github/workflows/windows.yml`: o mesmo num Windows, mais o Bloco de Notas, um navegador, a leitura em voz alta no Chrome,
  no Edge e no Firefox, a voz e o `navi.exe` aberto.
- `crates/navi-voice/tests`: a voz e o chamado com áudios de verdade, quando você tem os áudios (o começo de cada arquivo diz
  como).
- `scripts/simulation`: uma pessoa usando o `navi.exe` com teclado e mouse, em vídeo, numa tela comum e numa a 150%, como
  a dos notebooks. Só a IA segue um roteiro.
- `cargo run -p navi-app --example preview -- prints`: desenha as telas em PNG, sem abrir nada.
