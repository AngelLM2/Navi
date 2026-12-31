# O que o Navi faz

Esta página é para quem usa. Cada parte diz o que pedir, o que acontece, o que precisa ligar e até onde vai. Quer saber como
é por dentro? Veja [ARQUITETURA.md](ARQUITETURA.md).

## Para quem ele serve

| Se você… | Comece por | Peça assim |
|---|---|---|
| enxerga pouco, cansa de ler ou tem dislexia | [Ler, aumentar e apontar](#ler-aumentar-e-apontar) | “estou sem óculos, lê esse e-mail” |
| ainda está aprendendo a usar o computador | [Mostrar onde clicar](#ler-aumentar-e-apontar) | “me ensina a mandar este arquivo por e-mail” |
| estuda | [Perguntar e pesquisar](#perguntar-e-pesquisar) | “me explica este capítulo e depois me faz perguntas” |
| faz a mesma coisa muitas vezes no trabalho | [Fazer por você](#fazer-por-você) | “cadastra estes 20 clientes no sistema” |
| cuida de um negócio pequeno | [Fazer por você](#fazer-por-você) e [Rotinas](#rotinas) | “faz uma planilha com os gastos destes três meses” |
| programa, ou tem um site | [Projetos](#projetos) | “coloca um tema escuro no site” |

## Chamar

- **Atalho:** um toque em `Ctrl+Shift+Space` chama ou esconde. Dá para trocar em Ajustes.
- **Voz:** segure o atalho, fale e solte. O que você diz é escrito no seu computador, sem ir para a internet. Precisa baixar
  um modelo uma vez, em Ajustes > Voz: 335 MB o leve, 1,4 GB o mais preciso.
- **“Ei, Navi”:** vem desligado. Ligue em Ajustes > Voz e grave o seu jeito de chamar. Ele compara só o som e joga fora o
  resto enquanto ouve. Por aqui dá para dizer não; o sim de uma pergunta séria pede clique ou o atalho.
- **Mascote:** quando ninguém usa, o Navi vira um rostinho onde você deixar. Mostra num balão o que está fazendo e dorme
  quando é esquecido. Se preferir, é uma janela comum, ou some até ser chamado (Ajustes > Aparência).

## Ler, aumentar e apontar

<img src="imagens/ler-comigo.gif" width="560" alt="O Navi aumenta a letra de uma página, vai até a parte pedida e lê, marcando cada palavra">

| Peça | Acontece | Gasta IA? |
|---|---|---|
| “lê para mim”, ou `Win+Alt+L` | lê a página, o documento, a janela ou o texto de uma foto, marca cada palavra e desce junto | não |
| “mais devagar”, “volta”, “pula”, “pausa” | obedece enquanto lê. Tem botões também, e `Esc` para | não |
| “aumenta isso”, “volta ao normal” | aumenta a letra da página ou do documento; nos outros programas entra a Lupa do Windows | não |
| “onde eu clico para mandar?” | o mascote vai até o botão, diz o que fazer e espera, um passo de cada vez | sim |
| “estou sem óculos, lê a parte do prazo” | junta tudo: aumenta, acha a parte e lê | sim, para achar |

- **Precisa ligar?** Ler e aumentar, não. Para apontar, ligue o uso do computador em Ajustes > Ferramentas.
- **Só mostrar:** em Ajustes > Acessibilidade dá para pedir que ele nunca clique por você, só mostre.
- **O texto lido não vai para a IA nem para a internet.** A voz é a do Windows. Se faltar uma em português, ele mostra onde
  pôr, de graça.
- **Selecione um pedaço** para ouvir só ele. Um botão em cada resposta do Navi lê a resposta; sem o clique, ele fica quieto.
- **A janela do Navi** acompanha o tamanho de texto do Windows, ou o que você escolher, e tem alto contraste.
- **Até onde vai:** testado no Chrome, no Edge, no Firefox, no Bloco de Notas e em fotos. No Word e em leitores de PDF ainda
  não.

## Perguntar e pesquisar

- **Pesquisa na internet** com fontes, sem conta e sem chave. Com uma pergunta difícil, ele passa sozinho para um modelo mais
  forte; `Ctrl+Enter` vai direto para ele.
- **Usa o que está na tela:** o texto selecionado e a janela em que você estava vão junto, se você marcar.
- **Escreve** mensagens, e-mails e textos do jeito que você pede, e **salva planilhas** (CSV, que abre no Excel) em
  Documentos > Navi.
- **Tem habilidades** para pesquisar, comparar, escrever, resolver problemas e estudar. Aceita outras em `SKILL.md`.
- **Guarda as conversas** no seu computador. `Ctrl+H` mostra e procura.

## Fazer por você

Ele usa programas e sites como uma pessoa: lê o que há na janela, clica e digita.

- **No computador:** “escreve a lista de compras no Bloco de Notas”. Vem desligado; ligue em Ajustes > Ferramentas.
- **Em sites:** “abre a Wikipédia e procura a história do Recife”. Acontece numa janela própria do navegador que você já tem,
  com um perfil separado, sem as suas contas.
- **Muitas vezes:** dê uma lista e ele faz o primeiro, aprende o caminho e repete os outros, contando no balão. Se algo muda
  no meio, ele olha, conserta e segue de onde parou.
- **Já conhece 25 apps e sites**, como Excel, Gmail, WhatsApp e gov.br, e faz um mapa dos novos que usa.

Senha, cartão, código e “prove que não é um robô” são sempre com você. Quanto ele pergunta antes de agir é
[escolha sua](../README.md#quem-manda-é-você).

## Rotinas

- **Pelo nome:** “modo foco” abre de uma vez os programas e sites que você escolheu, sem gastar IA.
- **Por horário:** “seg a sex 08:30”, “a cada 30 min”. O Navi precisa estar aberto.
- **De uma tarefa que ele acabou de fazer:** “guarda isso como rotina e roda todo dia às 9h”.

## Projetos

<img src="imagens/projeto.png" width="480" alt="Cartão do Navi com três arquivos que mudaram, as linhas novas de um deles e o botão Desfazer">

`Ctrl+P` abre uma pasta sua: um site, um programa, um trabalho da faculdade.

1. Uma IA lê a pasta e **mostra o plano**. Nada muda antes do seu sim.
2. Ela faz. Se você escolheu um comando de teste, ele **confere**.
3. **Outra IA revisa.** O que estiver errado é consertado antes de chegar em você.
4. Você vê o que mudou em cada arquivo e pode **desfazer** tudo ou um só, com ou sem Git, mesmo se o computador desligar no
   meio.

Dá para ter vários trabalhos ao mesmo tempo e conversar de outra coisa enquanto isso. Dois na mesma pasta não se atropelam: o
segundo é feito numa cópia, e só entra quando você mandar.

## Quem responde

| Jeito | Quanto custa | Bom para |
|---|---|---|
| **Chave grátis do Gemini** | nada, com limite por dia. No grátis, o Google pode usar o que você envia | começar |
| **Seu plano** do Claude ou do ChatGPT | o que você já paga. Precisa do Claude Code ou do Codex instalado | quem já assina |
| **Chave de uma empresa** | o que ela cobrar por uso | quem quer escolher o modelo |
| **No seu computador**, pelo Ollama ou por outro endereço | nada, e nada sai do computador | quem tem uma máquina forte |

- **Um campo só:** cole a chave e ele descobre de quem ela é, entre 18 empresas, e testa só com a dona dela.
- **Uma equipe:** ligue mais de uma IA e peça “o que o Gemini acha?” ou “faça o Claude e o GPT discutirem isto”.
- **Limites à vista:** ele mostra quanto resta de cada plano e, quando um acaba, continua com outra IA.

<img src="imagens/equipe.png" width="480" alt="Duas IAs discutindo na janela do Navi se um plano mensal ou anual é melhor">

## O que ele aprende

- **Sobre você:** “me chama de Bia, e prefiro respostas curtas” fica guardado para as próximas conversas.
- **Com as suas correções:** “não, o total sempre na última linha” vira regra. O que você ensina vence o que já veio com ele.
- Tudo aparece em Ajustes > Memória, para ver, apagar ou desligar.

## Aparência

Em Ajustes > Aparência:

- **Nove temas**, os rices do [Ricing Manager](https://github.com/AngelLM2/RicingManagerWindows).
- **O mascote:** o tamanho, se fica por cima das outras janelas, se conta em balões o que está fazendo e depois de quanto tempo
  dorme.
- **Abrir junto com o Windows**, se você quiser.

## Ligar outras coisas nele

Ferramentas **MCP**: cole o endereço, o comando ou o JSON do servidor em Ajustes > Ferramentas.

## O que sai do seu computador

| O quê | Para onde vai |
|---|---|
| O que você pergunta, e o que marcar para ir junto | a IA que você escolheu |
| O que ele lê numa janela para fazer uma tarefa | a IA que você escolheu |
| O que é pesquisado | Exa e Parallel, que fazem a busca |
| A sua voz | para lugar nenhum: vira texto aqui mesmo |
| O que ele lê em voz alta | para lugar nenhum |
| O que ele lembra de você e as suas regras | ficam guardados aqui, e vão junto das perguntas para a IA que você escolheu |
| Conversas e rotinas guardadas | para lugar nenhum |
| Chaves | ficam no Gerenciador de Credenciais do Windows, e só vão para a dona de cada uma |

## O que ele não faz

- Não digita senha, cartão nem código, e não passa por “prove que não é um robô”.
- Não entra nas suas contas por você.
- Não fala as respostas sozinho.
- Não substitui a sua conferência: uma IA erra. Olhe o valor, o prazo e o destinatário antes de mandar.
- Não funciona fora do Windows.
