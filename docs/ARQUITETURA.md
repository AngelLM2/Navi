# Por dentro do Navi

Um workspace do Cargo com cinco partes. Cada uma só conhece as que estão abaixo dela.

```
navi-app         a janela, o mascote e o que cada clique faz (Slint)
  ├─ navi-voice      microfone e transcrição, no próprio computador
  ├─ navi-computer   ver e usar as janelas do Windows
  ├─ navi-browser    usar sites, pelo protocolo DevTools
  └─ navi-core       a IA, as ferramentas, as permissões e o que fica guardado
```

`navi-core` não conhece janela nem Windows: tudo nele pode ser testado em qualquer sistema.

## Onde procurar

| Quero mexer em… | Está em |
|---|---|
| conversar com uma IA por chave (Claude, OpenAI, Gemini, Ollama) | `navi-core/src/ai/chat.rs`, `provider.rs` |
| usar o plano do Claude ou do ChatGPT | `navi-core/src/ai/program.rs`; limites em `limits.rs` |
| o laço “pensa, usa ferramenta, continua” | `navi-core/src/ai/agent.rs` |
| o que pergunta antes de fazer | `navi-core/src/ai/bench.rs`; o que é sério em `tools/risk.rs` |
| repetir uma tarefa para uma lista | `navi-core/src/ai/repeat.rs` |
| as IAs conversando entre si | `navi-core/src/ai/team.rs` |
| o que a IA ouve no começo | `navi-core/src/ai/prompt.rs` |
| servidores MCP que o Navi usa | `navi-core/src/tools/mcp.rs` |
| as ferramentas do Navi para outro programa | `navi-core/src/tools/bridge.rs` |
| memória, rotinas, horários, mapas, ajustes, segredos | `navi-core/src/data/` |
| habilidades | `navi-core/skills/*.md` |
| ler janelas, clicar, digitar | `navi-computer/src/worker.rs`; o Windows em `windows.rs` |
| o mascote | `navi-app/src/app/pet.rs` e `ui/pet.slint` |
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

## O que fica guardado

Ajustes em `%APPDATA%\Navi\config`; o resto em `%LOCALAPPDATA%\Navi\data`, em arquivos que dá para ler e apagar:
`memoria.json`, `rotinas.json`, `lugares.json` (os mapas), `uso.json`, `conversas/`, `habilidades/`. Chaves ficam no
Gerenciador de Credenciais do Windows. Planilhas vão para `Documentos\Navi`.

## Testes

- `cargo test --workspace`: tudo que decide, com IA, mãos e programas de mentira. Eles falam o formato dos de verdade.
- `.github/workflows/windows.yml`: o mesmo num Windows, mais o Bloco de Notas, um navegador, a voz e o `navi.exe` aberto.
- `scripts/simulation`: uma pessoa usando o `navi.exe` com teclado e mouse, em vídeo. Só a IA segue um roteiro.
- `cargo run -p navi-app --example preview -- prints`: desenha as telas em PNG, sem abrir nada.
