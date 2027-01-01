# Por dentro do Navi

Esta página é para quem vai mexer no código. O que ele faz, para quem usa, está em [O-QUE-FAZ.md](O-QUE-FAZ.md).

Um workspace do Cargo com cinco partes. Cada uma só conhece as que estão abaixo dela.

```
navi-app         a janela, o mascote e o que cada clique faz (Slint)
  ├─ navi-voice      microfone, transcrição e vir pelo nome, no próprio computador
  ├─ navi-computer   ver e usar as janelas do Windows, ler em voz alta, gravar e dar aulas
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
| as aulas: o que é um passo, o arquivo `.aula`, o que é segredo, o que parece golpe | `navi-core/src/data/guides.rs` |
| gravar uma aula, e levar alguém por ela | `navi-computer/src/guide/`: quem ensina em `record.rs`, quem aprende em `teach.rs`, o Windows em `windows/` |
| a barra da aula, a revisão, mandar e receber | `navi-app/src/app/guide.rs`, `ui/guide.slint` (a barra) e `ui/guides.slint` (a página) |
| a guarda contra golpe: que endereço, comando ou programa é suspeito | `navi-core/src/data/guard.rs`; os sites oficiais em `navi-core/base/oficiais.toml` |
| olhar o que está na frente, e avisar | `navi-computer/src/guard/`; o balão em `navi-app/src/app/guard.rs` |
| vir quando é chamado pelo nome | `navi-voice/src/name.rs` (o som), `attention.rs` (quando), `call.rs` (as palavras) |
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

## O que custa uma pergunta

Tudo o que vai junto de uma pergunta é pago em todas. Por isso:

- **Kits** (`tools/kits.rs`): a IA vê sempre poucas ferramentas (pesquisar, ler páginas, lembrar, aprender) e uma que traz as outras,
  por assunto: computador, sites, leitura, rotinas, habilidades, equipe, projetos. Se a pergunta já diz o assunto (“abre a janela”), o
  kit vem na hora, sem uma ida a mais. O que se sabe de fazer bem aquilo (`base/licoes.toml`) vai com a primeira ferramenta do kit.
- **O limite por minuto** (`ai/pace.rs`) não está escrito em lugar nenhum que um programa leia: ele é aprendido da recusa (“Limit 8000,
  Requested 9531. Try again in 7s”). Daí em diante o que é mandado cabe, e quem espera é o Navi.
- **O que já foi lido** sai quando passa de 60 mil letras; as últimas leituras ficam.

Um teste da janela trava o peso de uma pergunta simples em 6 mil letras. Uma ferramenta nova entra num kit.

## O caminho de quem chama pelo nome

O microfone só fica aberto se a pessoa ligou. `attention.rs` percebe quando alguém começa a falar e `name.rs` compara o
começo com as gravações dela, em milésimos de segundo. Só o que parece um chamado acorda o modelo de voz, que confirma e
escreve o pedido. O resto é jogado fora enquanto é ouvido. Com o computador bloqueado, ele não atende.

O nome é gravado sem “ei”, que continua valendo na frente. Duas coisas protegem de gravação ruim: o pedaço tirado de uma frase não
pode parecer com o resto dela, e o quanto se aceita de diferença cai para quem fala todas as palavras de um jeito parecido. Medido
com dez vozes de computador num quarto com chiado: 37 de 40 chamados ouvidos, nenhum engano em 14 minutos de conversa comum e 7 em
180 frases escolhidas por começarem quase igual (“Davi”, “na vida”). `tests/name.rs` refaz a conta com os seus sons.

## O caminho da leitura em voz alta

`aloud.rs` pergunta em que janela a pessoa está, e `reading` a lê numa linha de execução própria, sem IA. `windows.rs` acha o
texto como fazem os leitores de tela (UI Automation), pula os menus e entrega um parágrafo de cada vez. Antes de falar, ele
olha um trecho maior para saber a língua: um título sozinho é curto demais. Quando a janela não
tem documento, lê o nome do que há nela; quando só há uma imagem, `picture.rs` pede ao Windows o texto da imagem.

A voz do Windows fala e diz em que palavra está: daí saem a marca e a hora de a página descer. Se a pessoa rolar a página,
ele a deixa em paz por alguns segundos. Se o mascote está em cima do texto, vai para o canto e volta no fim. Enquanto a voz
fala, o `Esc` é dela, e não da janela lida. O que foi lido não vai para a IA nem para a internet.

## O caminho de uma aula

Um passo é **o que se faz e em quê**, pelo nome que o Windows dá às coisas para quem não enxerga: “clicar no botão Exportar”.
Nunca um ponto da tela. É por isso que ela funciona em outra janela, outro tamanho e outro navegador.

**Quem ensina** (`record.rs`). Três linhas de execução dividem o trabalho, porque um programa pode levar um segundo para dizer o
que há nele, e nesse tempo a pessoa já clicou em outra coisa:

| Linha | O que faz |
|---|---|
| as mãos (`windows/hands.rs`) | vê, a cada 10 ms, onde o mouse foi apertado e se veio Enter, espaço, Tab ou um atalho como Ctrl+S. De qualquer outra tecla, só sabe que houve uma |
| o que está debaixo (`windows/under.rs`) | pergunta o que é aquilo no instante do clique, ou antes, se o mouse parou ali: depois a página pode ter mudado |
| quem anota (`record.rs`) | recebe tudo na ordem em que foi feito e transforma em passos |

O que foi escrito é lido da própria caixa, e nunca de uma caixa de senha ou que se chame CPF, cartão, código. Abas e favoritos
viram “abra o site tal”: quem aprende não tem os mesmos.

**Quem aprende** (`teach.rs`). A cada quarto de segundo ele procura a coisa deste passo na janela da frente. Achou, `pet.rs` põe o
anel e leva o mascote. O passo termina quando a pessoa faz; se ela fez outra coisa, nada anda. Se a coisa não está lá e a de um
dos próximos passos está, este não era preciso (como entrar numa conta em que já se está). Uma página lenta pode enganar: por
isso ele espera antes de pular, e volta se a coisa aparecer.

Tudo que decide está em `record.rs` e `teach.rs`, sem Windows, com testes para cada situação. A pasta `windows/` só responde: o que
é isto, onde está aquilo.

**Uma aula que chega** é um arquivo de texto escrito por outra pessoa, e pode mentir. `guides.rs` só aceita o que sabe mostrar,
corta endereços, decide de novo o que é segredo pelo nome do campo e procura sinais de golpe no que o passo faz, não no que ele
diz. Dois cliques num `.aula` abrem um segundo Navi, que passa o caminho ao primeiro (`abrir.txt`, na pasta dele) e sai.

## O caminho de um aviso

A guarda (`navi-computer/src/guard/mod.rs`) olha, a cada 0,7 s, que janela está na frente. Se é a mesma, com o mesmo título, para
aí. Se mudou, pergunta uma coisa só:

| Na frente | O que ela lê |
|---|---|
| um navegador | o que diz a barra de endereço, se ninguém está escrevendo nela |
| o Executar (`Windows+R`) ou um terminal | o texto copiado |
| outro programa | nada: basta o nome dele |

Quem decide é `navi-core/src/data/guard.rs`, sem Windows e sem internet: compara o endereço com os sites oficiais
(`oficiais.toml`) e com os domínios que o Banco Central conferiu (`verificados.txt`). Só um sinal forte vira aviso, e o endereço
não é guardado. A exceção é o que a pessoa manda calar, que fica nos ajustes.

**Não ande pela janela até a barra.** Um navegador feito do Chrome prepara a página inteira para quem não enxerga assim que
alguém pergunta algo a ela, mesmo que seja só “você é uma página?”, para pular. Medido numa página pesada, isso custava 27% de um
núcleo e 65 MB, para sempre. Por isso `guard/windows.rs` aponta para onde a barra costuma estar, sempre acima da página, e
pergunta só ali: a diferença cai para menos de 1%, dentro do que o navegador oscila sozinho. `tests/guard.rs` mede isso no Chrome e no Edge a cada mudança. No Firefox não há esse caminho: perguntar pela barra acorda o
navegador inteiro (57 MB e 2 a 4% de um núcleo, na mesma página), e por isso lá a pessoa é quem liga.

**Para afinar o que ela acusa**, rode contra uma lista grande de sites de verdade antes. Do milhão mais visitado (lista Tranco),
ela acusa 5.

## O caminho de uma versão nova

`navi-core/src/update.rs` decide (há uma mais nova? é ela mesma? pode tentar de novo?) e `navi-app/src/app/update.rs` faz. Só vale a
última versão do repositório, maior que esta, num arquivo `navi.exe` cujo SHA-256 o GitHub informa; os desvios só vão para endereços
do GitHub, por HTTPS.

Um programa aberto não pode ser sobrescrito no Windows, mas pode mudar de nome. Então: o arquivo novo é aberto com `--versao`, e só
serve se disser a versão certa; o que está em uso vira `navi-anterior.exe`; o novo toma o lugar; este fecha e abre o outro, que apaga
o anterior. Antes disso fica escrito em `atualizacao/estado.json` que foi tentado, para nunca tentar sem fim.

Quem publica uma versão no repositório chega aos computadores de quem usa: a conta do GitHub precisa de verificação em duas etapas. O
programa ainda não tem assinatura digital. Nos testes, `NAVI_ATUALIZA=http://127.0.0.1:<porta>/` troca a origem, só por este
computador; `nunca` desliga.

## O que fica guardado

Ajustes em `%APPDATA%\Navi\config`; o resto em `%LOCALAPPDATA%\Navi\data`, em arquivos que dá para ler e apagar:
`memoria.json`, `licoes.json` (o que aprendeu), `rotinas.json`, `aulas.json`, `aula-aberta.json` (a que está sendo conferida),
`lugares.json` (os mapas), `projetos.json`, `uso.json`,
`conversas/`, `trabalhos/` (como os arquivos eram, para desfazer; some com a conversa), `habilidades/` e
`voz/chamado.json` (a forma do som do nome, não a gravação). Chaves ficam no Gerenciador de Credenciais do
Windows. Planilhas e aulas para mandar vão para `Documentos\Navi`. No registro do Windows, só da pessoa e só se ela quiser: abrir o
Navi junto com o computador, e abrir arquivos `.aula` com dois cliques (vale depois da primeira aula guardada).

## Testes

- `cargo test --workspace`: tudo que decide, com IA, mãos e programas de mentira. Eles falam o formato dos de verdade.
- `.github/workflows/windows.yml`: o mesmo num Windows, mais o Bloco de Notas, um navegador, a leitura em voz alta no Chrome,
  no Edge e no Firefox, uma aula gravada e dada neles, no Bloco de Notas e nos Ajustes, a voz, a guarda contra golpe (se
  vê, e quanto pesa) e o `navi.exe` aberto.
- `crates/navi-voice/tests`: a voz e o chamado com áudios de verdade, quando você tem os áudios (o começo de cada arquivo diz
  como).
- `scripts/simulation`: uma pessoa usando o `navi.exe` com teclado e mouse, em vídeo, numa tela comum e numa a 150%, como
  a dos notebooks. Só a IA segue um roteiro.
- `cargo run -p navi-app --example preview -- prints`: desenha as telas em PNG, sem abrir nada.
