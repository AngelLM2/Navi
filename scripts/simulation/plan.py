"""Faz o papel do Claude Code: fala as mesmas linhas de JSON e usa as ferramentas do Navi por MCP, como ele.

O que e de verdade: o navi.exe chama este programa como chamaria o outro, pelo mesmo caminho. O que nao e: quem
responde. Aqui e este arquivo, no lugar do plano de alguem.
"""

import json
import pathlib
import re
import sys
import time
import urllib.request

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
PALAVRAS = sys.argv[1:]
AQUI = pathlib.Path(__file__).parent


def diz(**linha):
    print(json.dumps(linha, ensure_ascii=False), flush=True)


def depois_de(nome):
    return PALAVRAS[PALAVRAS.index(nome) + 1] if nome in PALAVRAS else None


def usa(nome, **argumentos):
    """Uma ferramenta do Navi, pela ponte que ele abriu."""
    navi = json.loads(pathlib.Path(depois_de("--mcp-config")).read_text(encoding="utf-8"))["mcpServers"]["navi"]

    def pede(metodo, **parametros):
        corpo = json.dumps({"jsonrpc": "2.0", "id": 1, "method": metodo, "params": parametros}).encode()
        pedido = urllib.request.Request(navi["url"], corpo, {**navi["headers"], "content-type": "application/json"})
        return json.loads(urllib.request.urlopen(pedido, timeout=300).read())["result"]

    pede("initialize", protocolVersion="2025-06-18", capabilities={}, clientInfo={"name": "plano", "version": "1"})
    nomes = [ferramenta["name"] for ferramenta in pede("tools/list")["tools"]]
    assert nome in nomes, nomes
    return pede("tools/call", name=nome, arguments=argumentos)["content"][0]["text"]


def fala(texto):
    for pedaco in re.findall(r"(?s).{1,14}", texto):
        diz(type="stream_event", event={"type": "content_block_delta", "delta": {"type": "text_delta", "text": pedaco}})
        time.sleep(0.03)
    diz(type="result", subtype="success", is_error=False, result=texto, session_id="bia",
        usage={"input_tokens": 900, "output_tokens": 60})


if PALAVRAS[:2] == ["auth", "status"]:
    diz(loggedIn=True)
elif "/usage" in PALAVRAS:
    volta = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 2 * 3600))
    semana = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 3 * 86400))
    diz(type="assistant", usage_report={"session": {}, "rate_limits": {"limits": [
        {"kind": "session", "group": "session", "percent": 64, "resets_at": volta},
        {"kind": "weekly_all", "group": "weekly", "percent": 31, "resets_at": semana}]}})
else:
    pedido = sys.stdin.read()
    diz(type="system", subtype="init", session_id="bia")
    time.sleep(0.8)
    if (AQUI / "acabou").exists():
        diz(type="result", subtype="success", is_error=True, result="You've hit your session limit · resets 3pm", session_id="bia")
    elif "This is the last round" in pedido:
        fala("O Gemini me convenceu no começo do ano. Fico com: mensal para quem chega, anual para quem já comprou.")
    elif "Other AIs are answering" in pedido:
        fala("Anual, com 2 meses grátis: paga o estoque de dezembro e a cliente volta o ano todo.")
    elif "total vai sempre" in pedido:
        usa("Navi__learn", rule="Planilhas com o total na última linha")
        fala("Certo, Bia. Da próxima vez já sai assim.")
    elif "gosto das planilhas" in pedido:
        regras = pathlib.Path(depois_de("--system-prompt-file")).read_text(encoding="utf-8")
        fala("O total na última linha." if "Planilhas com o total na última linha" in regras else "Ainda não sei.")
    elif "planilha" in pedido:
        dito = usa("Navi__save_table", name="gastos da Bia", columns=["Mês", "Aluguel", "Mercado"],
                   rows=[["Outubro", 900, 612.4], ["Novembro", 900, 580], ["Dezembro", 900, 733.9]])
        fala("Pronto, Bia! A planilha está em Documentos, na pasta Navi." if "Written" in dito else f"Não deu: {dito}")
    elif "reply with a plan" in pedido:
        fala("PLAN\n1. Trocar “Bem vindo” por “Boas-vindas à loja da Bia”\n2. Mudar só o index.html\n3. Abrir a página e ler a saudação")
    elif "said yes to your plan" in pedido:
        # Na pasta em que o Navi o abriu, como o de verdade.
        pagina = pathlib.Path("index.html")
        pagina.write_bytes(pagina.read_bytes().replace(b"Bem vindo", "Boas-vindas à loja da Bia".encode()))
        time.sleep(1)
        fala("Pronto: a página agora dá boas-vindas a quem chega.")
    elif "discutirem" in pedido:
        usa("Equipe__discuss", topic="Clube de assinatura da loja: plano mensal ou anual?", who=["claude-code", "gemini"], rounds=2)
        fala("Os dois concordam: **mensal para quem chega, anual para quem já comprou**. Eu começaria assim.")
    else:
        fala("Oi, Bia! Estou respondendo pelo seu plano.")
