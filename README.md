# Navi

**O assistente que mora no canto da tela do Windows.** Chame, peça e volte ao que estava fazendo: ele pesquisa, escreve, mexe
nos programas, lê em voz alta e mostra onde clicar. Grátis, de código aberto e com a IA que você escolher.

**[Baixar para Windows](https://github.com/AngelLM2/Navi/releases/latest)** · [O que ele faz](docs/O-QUE-FAZ.md) ·
[Por dentro](docs/ARQUITETURA.md) · [Contar um problema](https://github.com/AngelLM2/Navi/issues)

| “Me ensina a baixar o relatório” | “Estou sem óculos, lê a parte das crianças” |
|---|---|
| <img src="docs/imagens/aula.gif" alt="Uma aula: o mascote do Navi vai de um campo ao outro de uma loja, põe um anel em volta de cada um, e espera a pessoa escrever e clicar"> | <img src="docs/imagens/ler-comigo.gif" alt="O Navi aumenta a letra de uma página, vai até a parte pedida e lê, marcando cada palavra"> |

**Estado: 3.0.0-alpha.6.** É uma versão de teste: experimente, e fique olhando quando ele mexer no seu computador.

## Por que ele é útil

- **Ele faz, não só explica.** Um chat diz “clique em Exportar”. O Navi abre o programa, clica e digita, e pergunta antes de
  enviar, comprar ou apagar
- **Ensina o que você ensinou.** Faça uma tarefa uma vez, e ele leva sua mãe, seu colega ou seu aluno pelos mesmos passos, na
  tela deles, esperando em cada um. Sem IA, sem conta e sem ver senha
- **Ajuda quando a tela atrapalha.** Lê a página com você, marca cada palavra, aumenta a letra e leva o mascote até o botão
  certo. É para quem enxerga pouco, para quem cansa de ler e para quem ainda está aprendendo
- **Avisa quando parece golpe.** Se o site finge ser o seu banco, ou se vão fazer você colar um comando, o mascote fala na
  hora. É conferido no seu computador, sem IA. Não pega todos
- **A IA é a que você já tem.** Uma chave grátis do Gemini, o seu plano do Claude ou do ChatGPT, qualquer uma de 18 empresas
  ou uma no seu próprio computador. Quando o limite de uma acaba, outra continua
- **Faz uma vez e repete.** Dê uma lista de clientes: ele cadastra o primeiro, aprende o caminho e faz os outros sem gastar
  IA em cada um
- **Gasta pouco da sua IA.** Uma pergunta simples leva cerca de 1.250 tokens junto, e não o manual inteiro. Se a chave grátis
  tem limite por minuto, ele espera os segundos que faltam em vez de dar erro
- **Dá para voltar atrás.** Nos seus projetos ele mostra o plano, faz, outra IA revisa, e cada mudança tem desfazer
- **É leve, e é seu.** Um arquivo só, sem instalar, com uns 30 MB de memória quando está parado. Conversas, memória e chaves
  ficam no seu computador

No Brasil, [7,9 milhões de pessoas](https://agenciabrasil.ebc.com.br/direitos-humanos/noticia/2025-05/brasil-tem-144-milhoes-de-pessoas-com-deficiencia)
têm dificuldade permanente para enxergar, e
[3 em cada 10](https://agenciabrasil.ebc.com.br/educacao/noticia/2025-05/tres-cada-10-brasileiros-sao-analfabetos-funcionais-0),
de 15 a 64 anos, têm dificuldade para ler um texto. Ler junto, aumentar e apontar foram feitos pensando nelas.

Há assistentes mais rápidos, e bem mais caros. O Navi é para quem quer usar a IA que já tem, de graça se puder, sem ficar
preso a uma empresa.

## O que dá para pedir

| Você diz | Ele faz |
|---|---|
| “qual o melhor fone até 300 reais?” | pesquisa, compara e mostra de onde tirou |
| “lê para mim” | lê a página ou o documento em voz alta e desce junto |
| “onde eu clico para mudar a senha?” | leva o mascote até o botão e espera você |
| “vou te ensinar a marcar consulta” | anota os seus passos, para levar outra pessoa por eles |
| “cadastra estes clientes no sistema” | faz o primeiro, aprende e repete para os outros |
| “faz uma planilha dos meus gastos” | salva o arquivo em Documentos > Navi |
| “começar o dia” | abre de uma vez tudo o que você usa de manhã |
| “coloca um tema escuro no meu site” | mostra o plano, faz, pede revisão a outra IA e deixa desfazer |
| “o que o Gemini acha disto?” | chama outra IA para a conversa |

O resto, com o que precisa ligar e os limites de cada coisa, está em **[O que o Navi faz](docs/O-QUE-FAZ.md)**. E ele veste os
nove rices do [Ricing Manager](https://github.com/AngelLM2/RicingManagerWindows).

## Começar

1. Baixe o [`navi.exe`](https://github.com/AngelLM2/Navi/releases/latest). Não precisa instalar.
2. Abra. Ele ainda não tem assinatura digital, então o Windows pode avisar que não o reconhece. A soma do arquivo está na
   página da versão, para você conferir.
3. Escolha quem responde. O jeito mais fácil é a chave grátis do Gemini: a primeira tela mostra o caminho.

Precisa do Windows 10 ou 11 de 64 bits. Para falar com ele, também de um processador com AVX2, o que a maioria tem desde 2013.

## O que ele ainda não faz

- Só existe para Windows.
- Não digita senha, cartão nem código, e não passa por “prove que não é um robô”: essa parte é sua.
- A voz que lê é a do Windows, clara mas simples. Se faltar uma em português, ele mostra onde pôr, de graça.
- Uma IA erra. Confira o que importa, como um valor, um prazo ou um destinatário.
- Falta testar com dois monitores, no Word, em leitores de PDF e no Windows 10.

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

## Teclas

| Tecla | Faz |
|---|---|
| `Ctrl+Shift+Space` | toque: chama ou esconde. Segurado: ouve. Dá para trocar |
| `Enter` / `Shift+Enter` | envia / pula linha |
| `Ctrl+Enter` | envia direto para o modelo forte |
| `Ctrl+P` | projetos |
| `Ctrl+H` | conversas guardadas |
| `Ctrl+L` | aulas |
| `Esc` | recusa, para, fecha os ajustes ou volta a ser o mascote |
| `Ctrl+N` | nova conversa |
| `Ctrl+,` | ajustes: primeiro os poucos que quase todo mundo usa |
| `Win+Alt+L` | lê em voz alta; de novo, pausa e continua. `Esc` para |
| `Win+Alt+P` / `Win+Alt+V` | durante uma aula: próximo passo / voltar um passo |

Os ajustes ficam em `%APPDATA%\Navi\config\settings.toml`, se preferir mexer pelo arquivo.

## Compilar

Precisa do [Rust](https://rustup.rs), do [CMake](https://cmake.org/download/) (para a voz) e, no Windows, das
[ferramentas de C++ do Visual Studio](https://visualstudio.microsoft.com/visual-cpp-build-tools/).
Sem voz, não precisa do CMake: `cargo build --release -p navi-app --no-default-features`.

```sh
cargo run --release            # abre o Navi
cargo test --workspace         # testes
cargo run -p navi-app --example preview -- prints   # desenha as telas em PNG, sem abrir nada
```

## Por dentro

| Pasta | O que é |
|---|---|
| `crates/navi-app` | a janela, o mascote e as telas |
| `crates/navi-core` | a IA, as ferramentas, os projetos, as permissões e o que fica guardado; não conhece janela nem Windows |
| `crates/navi-computer` | ver e usar as janelas do Windows, ler em voz alta, gravar e dar aulas, a guarda contra golpe |
| `crates/navi-browser` | usar sites no navegador da pessoa |
| `crates/navi-voice` | microfone, transcrição e vir quando é chamado pelo nome |
| `scripts` | o que abre o Navi num Windows de verdade e confere, com vídeo |
| `docs` | [o que ele faz](docs/O-QUE-FAZ.md) e [como tudo se encaixa](docs/ARQUITETURA.md) |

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
