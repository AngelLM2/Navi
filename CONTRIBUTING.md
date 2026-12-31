# Como contribuir

1. Leia [docs/ARQUITETURA.md](docs/ARQUITETURA.md): a tabela diz em que arquivo mexer.
2. Instale o que está em “Compilar”, no [README](README.md#compilar).
3. Antes de abrir um pull request:

   ```sh
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   python scripts/licenses.py     # só se mudou alguma biblioteca
   ```

As mudanças entram pela branch `testes`. Quando a rodada do Windows passa nela, vão para a `main`.

O que se espera do código:

- Nome de arquivo, função e comentário em inglês; o que a pessoa lê na tela, em português simples.
- Uma ferramenta nova diz o que faz em `ToolInfo` e, se pode causar algo que não se desfaz, responde em `danger` olhando o
  que está lá de verdade, não o que a IA disse.
- `unsafe` só em `windows.rs` e `desktop.rs`, com o motivo escrito ao lado.
- Mudou uma tela? Rode o `preview` e ponha a imagem de antes e a de depois no pull request.
- Chave, senha ou código nunca entram em teste, log ou arquivo de ajuste.
