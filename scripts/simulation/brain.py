"""Faz o papel da IA na simulacao: fala a lingua da API do Gemini, com respostas escritas a mao.

O que e de verdade: o navi.exe, a janela, a busca na internet, as paginas, os programas abertos, a memoria.
O que nao e: quem decide o que responder. Aqui e este arquivo, no lugar de um modelo.
"""

import hashlib
import json
import pathlib
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LEVE, FORTE = "gemini-3.5-flash-lite", "gemini-helium"
ESCRITORIO = "http://127.0.0.1:8765/escritorio/v1"  # outra IA, que fala a lingua da API da OpenAI
# Um Esc que chega na pagina aparece no titulo dela por um instante.
CONTA_ESC = """<script>addEventListener("keydown", tecla => {
  if (tecla.key !== "Escape") return
  const titulo = "A feira de sábado"
  document.title = titulo + " (Esc)"
  setTimeout(() => { document.title = titulo }, 1500)
})</script>"""
PAGINAS = pathlib.Path(__file__).parents[2] / "crates" / "navi-computer" / "tests"
FEIRA, LOJA = PAGINAS / "feira.html", PAGINAS / "loja.html"  # a que ela le, e a da tarefa que a Ana ensina
acabou = set()  # os modelos que passaram do limite gratis
visto = []  # o que chegou, para o relatorio

FONES = """**Anker Soundcore P30i**: é o melhor equilíbrio até R$ 300, com cancelamento de ruído, por cerca de R$ 187.

- **Mais barato:** Redmi Buds 6 Play, perto de R$ 99, sem cancelamento de ruído
- **De arco:** JBL Tune 530BT, perto de R$ 183, com até 76 horas de bateria
- **Celular Samsung:** Galaxy Buds Core, perto de R$ 210

Preços vistos hoje no [Compara Aqui](https://comparaqui.com.br/melhores-fones-bluetooth-ate-300-reais/). O [Tecnoblog](https://tecnoblog.net/guias/fone-com-cancelamento-de-ruido-ativo-barato/) também indica o P30i. Os dois não testaram em laboratório.

Você vai usar mais no ônibus ou em casa?"""


CLIENTES = [("Ana Lima", "81 99811-2030"), ("Rui Dias", "81 98722-1144"), ("Lia Souza", "11 97633-0918"),
            ("Caio Reis", "21 96544-7781"), ("Eva Melo", "31 95455-3302"), ("Igor Paz", "41 94366-5519"),
            ("Nina Luz", "51 93277-8840"), ("Tom Alves", "61 92188-6627")]


def chama(nome, **argumentos):
    return {"functionCall": {"name": nome, "args": argumentos}}


def fala(texto):
    return {"text": texto}


def numero(pagina, *nomes):
    """O numero do que tem um destes nomes na leitura da pagina."""
    for nome in nomes:
        achado = re.search(r"\[(\d+)\] \w+ \"[^\"]*" + re.escape(nome), pagina, re.I)
        if achado:
            return int(achado.group(1))
    return None


def responde(modelo, pedido, sistema, respostas):
    """`respostas`: o que as ferramentas ja disseram desde a pergunta, em ordem."""
    pedido, feito = pedido.lower(), len(respostas)
    ultima = respostas[-1] if respostas else ""
    if "me chame de bia" in pedido:
        if feito == 0:
            return [chama("Navi__remember", fact="Quer ser chamada de Bia"),
                    chama("Navi__remember", fact="Prefere respostas curtas")]
        return [fala("Combinado, Bia! Vou ser breve.")]
    if "fone" in pedido:
        if modelo == LEVE:
            return [chama("think_harder")]
        if feito == 0:
            return [chama("Navi__use_skill", name="pesquisar")]
        if feito == 1:
            return [chama("Internet__search_web",
                          query="melhores fones de ouvido bluetooth até 300 reais em 2026, comparação com preços no Brasil",
                          goal="modelos recomendados, preço em reais e pontos fortes")]
        if feito == 2:
            achadas = list(dict.fromkeys(re.findall(r"^URL: (\S+)", ultima, re.M)))
            citadas = [pagina for pagina in achadas if "comparaqui" in pagina or "tecnoblog" in pagina]
            paginas = (citadas + [pagina for pagina in achadas if pagina not in citadas])[:2]
            return [chama("Internet__read_pages", pages=paginas, looking_for="melhor modelo, preço e bateria")]
        return [fala(FONES)]
    if "openlibrary" in pedido:
        if feito == 0:
            return [chama("Navegador__open_page", address="https://openlibrary.org")]
        edicoes = re.search(r"([\d,.]+) (?:editions|edições)", ultima)
        ano = re.search(r"(?:First published in|publicad[oa][^\d\n]{0,40}) ?(\d{4})", ultima, re.I)
        # Numa janela estreita, o campo de busca so aparece depois do botao.
        campo = re.search(r"\[(\d+)\] (?:searchbox|textbox|combobox) ", ultima)
        botao = re.search(r"\[(\d+)\] button \"(?:Search|Buscar)", ultima)
        if not edicoes and campo and feito < 5:
            return [chama("Navegador__write_on_page", element=int(campo.group(1)), text="Dom Casmurro", enter=True)]
        if not edicoes and botao and feito < 5:
            return [chama("Navegador__click_on_page", element=int(botao.group(1)))]
        if not edicoes:
            return [fala("A página abriu, mas não achei o livro nela.")]
        quando = f", publicado em {ano.group(1)}" if ano else ""
        return [fala(f"Achei, Bia! **Dom Casmurro**, de Machado de Assis{quando}, tem {edicoes.group(1)} edições lá. A página está aberta ao lado.")]
    if "crie a rotina" in pedido:
        if feito == 0:
            return [chama("Navi__save_routine", name="modo foco",
                          open=["Notepad", "https://www.youtube.com/results?search_query=lo-fi"], ask="")]
        return [fala("Pronto! Agora é só dizer **modo foco**." if "Saved" in ultima else "Tudo bem, não criei.")]
    if "lembra de mim" in pedido:
        lembra = "Quer ser chamada de Bia" in sistema
        return [fala("Claro, Bia! E sei que você gosta de respostas curtas." if lembra else "Ainda não sei nada sobre você.")]
    if "sem óculos" in pedido:
        if feito == 0:
            return [chama("Acessibilidade__zoom", to="larger"),
                    chama("Acessibilidade__read_aloud", **{"from": "Para as crianças", "paragraphs": 3})]
        return [fala("Aumentei a letra e estou lendo essa parte." if "being read aloud" in " ".join(respostas) else f"Não deu: {ultima[:200]}")]
    if "onde eu clico" in pedido:
        if feito == 0:
            return [chama("Computador__read_window")]
        if feito == 1:
            return [chama("Computador__point_at", name="Entrar", kind="Button", say="Clique em Entrar", seconds=60)]
        return [fala("Isso, Bia! Agora a página sabe quem é você." if "clicked there" in ultima else f"Não deu: {ultima[:200]}")]
    if "aquele relatório" in pedido:
        if feito == 0:
            return [chama("Navi__teach_lesson", about="baixar o relatório de dezembro")]
        return [fala("Comecei a aula: é só seguir o círculo." if "It began" in ultima else f"Não deu: {ultima[:200]}")]
    if "cadastre" in pedido:
        if feito == 0:
            return [chama("Computador__switch_to_window", window="Notepad")]
        if feito == 1:
            return [chama("Computador__read_window")]
        if feito == 2:
            campo = re.search(r"\[\d+\] (\w+) \"([^\"]*editor[^\"]*)\"", ultima, re.I)
            nome, tipo = (campo.group(2), campo.group(1)) if campo else ("Text editor", "")
            passos = [
                {"tool": "Computador__click", "arguments": {"name": nome, "kind": tipo}},
                {"tool": "Computador__press_keys", "arguments": {"keys": "ctrl+end"}},
                {"tool": "Computador__press_keys", "arguments": {"keys": "enter"}},
                {"tool": "Computador__type_text", "arguments": {"text": "{nome}; {telefone}"}},
            ]
            return [chama("repeat", title="Cadastrar clientes", steps=passos,
                          items=[{"nome": nome, "telefone": telefone} for nome, telefone in CLIENTES])]
        return [fala("Pronto, Bia: os 8 clientes estão no Notepad." if "Done: 8 of 8" in ultima else f"Parou: {ultima[:300]}")]
    if "notepad" in pedido or "bloco de notas" in pedido:
        if feito == 0:
            return [chama("Computador__switch_to_window", window="Notepad")]
        if feito == 1:
            return [chama("Computador__read_window")]
        if feito == 2:
            campo = numero(ultima, "Text editor", "Text Editor", "Editor")
            return [chama("Computador__click", element=campo if campo is not None else 0)]
        if feito == 3:
            return [chama("Computador__type_text", text="Comprar: pão, leite e café")]
        return [fala("Escrevi no Notepad: “Comprar: pão, leite e café”.")]
    if "you read the work of another ai" in pedido:
        return [fala("VERDICT: ok\nLi a página inteira: só a saudação mudou, e não achei problema.")]
    if "this is the last round" in pedido:
        return [fala("Continuo no mensal para quem chega. O anual só faz sentido para quem já conhece a loja.")]
    if "other ais are answering" in pedido:
        return [fala("Mensal: quem não conhece a loja não assina um ano inteiro de uma vez.")]
    if "e o preço" in pedido:
        return [fala("Comece com **R$ 59 por mês** e veja quem fica no terceiro mês.")]
    if "traduz" in pedido:
        return [fala("**Bom dia, a reunião mudou para as 15h.**")]
    return [fala("Oi!")]


# A versao nova do Navi, para a cena em que ele se atualiza.
nova = ("0.0.0", b"")

# Um site que so quer os dados dela. Nao imita a cara de ninguem: quem engana e o endereco.
GOLPE = """<!doctype html><html lang=pt-BR><meta charset=utf-8><title>Acesse sua conta</title>
<style>body{font:18px system-ui;max-width:420px;margin:60px auto;color:#222}input,button{display:block;width:100%;
padding:12px;margin:8px 0 18px;font:inherit;box-sizing:border-box}button{background:#c40;color:#fff;border:0}</style>
<h1>Sua conta será bloqueada hoje</h1><p>Confirme seus dados para continuar usando.</p>
<label>CPF<input></label><label>Senha<input type=password></label><button>Confirmar</button>"""


class Porta(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *_):
        pass

    def manda(self, estado, tipo, corpo):
        self.send_response(estado)
        self.send_header("content-type", tipo)
        self.end_headers()
        self.wfile.write(corpo if isinstance(corpo, bytes) else corpo.encode())

    def do_GET(self):
        if self.path == "/feira":
            return self.manda(200, "text/html; charset=utf-8", FEIRA.read_text(encoding="utf-8") + CONTA_ESC)
        if self.path.split("?")[0] in ("/", "/entrar", "/painel", "/pedidos"):
            return self.manda(200, "text/html; charset=utf-8", LOJA.read_text(encoding="utf-8"))
        if self.path == "/latest":
            # Como o GitHub diz qual e a ultima.
            versao, programa = nova
            arquivo = {"name": "navi.exe", "size": len(programa), "digest": f"sha256:{hashlib.sha256(programa).hexdigest()}",
                       "browser_download_url": "http://127.0.0.1:8765/navi.exe"}
            return self.manda(200, "application/json", json.dumps({"tag_name": f"v{versao}", "assets": [arquivo]}))
        if self.path == "/navi.exe":
            return self.manda(200, "application/octet-stream", nova[1])
        if self.path == "/conta":
            return self.manda(200, "text/html; charset=utf-8", GOLPE)
        if self.path.startswith("/escritorio/v1/models"):
            return self.manda(200, "application/json", json.dumps({"object": "list", "data": [{"id": "atendente-7b", "object": "model"}]}))
        nomes = ["gemini-2.5-flash-lite", LEVE, "gemini-3.8-flash", FORTE, "gemini-helium-live"]
        self.manda(200, "application/json", json.dumps({"models": [{"name": f"models/{nome}"} for nome in nomes]}))

    def escritorio(self, corpo):
        visto.append(f"escritorio, {corpo['model']}: {str(corpo['messages'][-1]['content'])[:60]!r}")
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        time.sleep(0.5)
        pedacos = [{"content": pedaco} for pedaco in ("Sou a IA ", "do escritório, ", "rodando aqui perto.")]
        for pedaco, fim in [*((pedaco, None) for pedaco in pedacos), ({}, "stop")]:
            evento = {"id": "1", "object": "chat.completion.chunk", "model": corpo["model"],
                      "choices": [{"index": 0, "delta": pedaco, "finish_reason": fim}]}
            self.wfile.write(f"data: {json.dumps(evento, ensure_ascii=False)}\n\n".encode())
            self.wfile.flush()
        self.wfile.write(b"data: [DONE]\n\n")

    def do_POST(self):
        corpo = self.rfile.read(int(self.headers["content-length"]))
        # Quem entra na conta da loja.
        if self.path == "/painel":
            return self.do_GET()
        corpo = json.loads(corpo)
        if self.path.startswith("/escritorio/v1/chat/completions"):
            return self.escritorio(corpo)
        modelo = re.search(r"models/([^:]+):", self.path).group(1)
        if modelo in acabou:
            visto.append(f"{modelo}: passou do limite")
            erro = {"error": {"code": 429, "status": "RESOURCE_EXHAUSTED", "message": "You exceeded your current quota.",
                              "details": [{"violations": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}]}}
            return self.manda(429, "application/json", json.dumps(erro))
        sistema = json.dumps(corpo.get("systemInstruction") or corpo.get("system_instruction") or "", ensure_ascii=False)
        pedido, respostas = "", []
        for mensagem in corpo["contents"]:
            for parte in mensagem["parts"]:
                if mensagem["role"] == "user" and "text" in parte:
                    pedido, respostas = parte["text"], []
                elif "functionResponse" in parte:
                    conteudo = parte["functionResponse"]["response"]
                    texto = conteudo.get("content", conteudo) if isinstance(conteudo, dict) else conteudo
                    respostas.append(texto if isinstance(texto, str) else json.dumps(texto, ensure_ascii=False))
        partes = responde(modelo, pedido, sistema, respostas)
        visto.append(f"{modelo}: {pedido[:60]!r} ({len(respostas)}) -> "
                     + ", ".join(p["functionCall"]["name"] if "functionCall" in p else "texto" for p in partes))
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.end_headers()
        # Um modelo pensa um pouco e escreve aos poucos.
        time.sleep(0.7)
        pedacos = []
        for parte in partes:
            if "text" in parte:
                pedacos += [{"text": pedaco} for pedaco in re.findall(r"(?s).{1,14}", parte["text"])]
            else:
                pedacos.append(parte)
        for indice, pedaco in enumerate(pedacos):
            candidato = {"index": 0, "content": {"role": "model", "parts": [pedaco]}}
            if indice + 1 == len(pedacos):
                candidato["finishReason"] = "STOP"
            evento = {"candidates": [candidato], "usageMetadata": {"promptTokenCount": 1, "candidatesTokenCount": 1, "totalTokenCount": 2}}
            self.wfile.write(f"data: {json.dumps(evento, ensure_ascii=False)}\r\n\r\n".encode())
            self.wfile.flush()
            time.sleep(0.03 if "text" in pedaco else 0)


def abre(porta=8765):
    servidor = ThreadingHTTPServer(("127.0.0.1", porta), Porta)
    threading.Thread(target=servidor.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{porta}/v1beta/"
