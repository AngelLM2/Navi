"""A Bia abre o Navi pela primeira vez e usa num dia comum. Teclado e mouse de verdade, num Windows de verdade.

Cada passo confere o que apareceu na janela; o video e os prints ficam em `simulacao/`.
"""

import ctypes
import json
import math
import os
import pathlib
import random
import subprocess
import sys
import threading
import time
import traceback

import imageio_ffmpeg
import uiautomation as auto
from PIL import Image, ImageDraw, ImageFont, ImageGrab

import cerebro

EXE, SAIDA = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path("simulacao")
SAIDA.mkdir(exist_ok=True)
PASTA = pathlib.Path(os.environ["RUNNER_TEMP"]) / "bia"
AJUSTES = PASTA / "settings.toml"
auto.SetGlobalSearchTimeout(12)
legenda, gravando, notas, falhas = "", True, [], []


# ---- a gravacao ----

def filma():
    largura, altura = ImageGrab.grab().size
    largura, altura = largura // 2 * 2, altura // 2 * 2
    video = imageio_ffmpeg.write_frames(str(SAIDA / "bia.mp4"), (largura, altura + 56), fps=10, codec="libx264", quality=7,
                                        macro_block_size=2)
    video.send(None)
    letra = ImageFont.truetype("segoeuib.ttf", 24)
    inicio, quadro = time.time(), 0
    while gravando:
        tela = ImageGrab.grab().crop((0, 0, largura, altura)).convert("RGB")
        x, y = auto.GetCursorPos()
        lapis = ImageDraw.Draw(tela)
        seta = [(0, 0), (0, 19), (4, 15), (8, 23), (11, 22), (7, 14), (13, 14)]
        lapis.polygon([(x + a, y + b) for a, b in seta], fill="white", outline="black")
        inteira = Image.new("RGB", (largura, altura + 56), (16, 17, 26))
        inteira.paste(tela, (0, 56))
        ImageDraw.Draw(inteira).text((20, 12), legenda, font=letra, fill=(221, 227, 251))
        dados = inteira.tobytes()
        # O tempo do video e o da vida real, mesmo se a maquina atrasar.
        for _ in range(max(1, int((time.time() - inicio) * 10) - quadro)):
            video.send(dados)
            quadro += 1
        time.sleep(max(0, inicio + (quadro + 1) / 10 - time.time()))
    video.close()


def print_da_tela(nome):
    ImageGrab.grab().save(SAIDA / f"{nome}.png")


# ---- as maos da Bia ----

def navi():
    return auto.WindowControl(searchDepth=1, Name="Navi")


def controle(nome, tipo=None, espera=12):
    """O que tem este nome (ou comeca por ele) na janela do Navi."""
    fim = time.time() + espera
    while time.time() < fim:
        janela = navi()
        if janela.Exists(0.5, 0.1):
            for item, _ in auto.WalkControl(janela, maxDepth=40):
                if item.Name and item.Name.startswith(nome) and (tipo is None or item.ControlTypeName == tipo):
                    caixa = item.BoundingRectangle
                    if caixa.width() > 0 and caixa.height() > 0:
                        return item
        time.sleep(0.2)
    raise AssertionError(f"nao achei “{nome}” na janela")


def anda(x, y):
    de_x, de_y = auto.GetCursorPos()
    passos = max(8, int(math.dist((de_x, de_y), (x, y)) / 45))
    curva = random.uniform(-0.08, 0.08)
    for passo in range(1, passos + 1):
        t = passo / passos
        t = t * t * (3 - 2 * t)
        desvio = math.sin(t * math.pi) * curva
        ctypes.windll.user32.SetCursorPos(int(de_x + (x - de_x) * t + (y - de_y) * desvio), int(de_y + (y - de_y) * t - (x - de_x) * desvio))
        time.sleep(0.012)


def clica(nome, tipo="ButtonControl"):
    caixa = controle(nome, tipo).BoundingRectangle
    anda((caixa.left + caixa.right) // 2, (caixa.top + caixa.bottom) // 2)
    time.sleep(0.15)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.05)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    time.sleep(0.35)


def digita(texto):
    for letra in texto:
        auto.SendUnicodeChar(letra)
        time.sleep(random.uniform(0.018, 0.05))


TECLAS = {"ctrl": 0x11, "shift": 0x10, "enter": 0x0D, "esc": 0x1B, "espaco": 0x20, ",": 0xBC}


def aperta(*teclas):
    codigos = [TECLAS.get(tecla) or ord(tecla.upper()) for tecla in teclas]
    for codigo in codigos:
        ctypes.windll.user32.keybd_event(codigo, 0, 0, 0)
        time.sleep(0.03)
    for codigo in reversed(codigos):
        ctypes.windll.user32.keybd_event(codigo, 0, 2, 0)
    time.sleep(0.35)


def pede(texto):
    controle("Pergunta", "EditControl")
    digita(texto)
    time.sleep(0.4)
    aperta("enter")


def espera(texto, segundos=45):
    """Ate aparecer na janela do Navi."""
    fim = time.time() + segundos
    while time.time() < fim:
        if texto.lower() in tudo().lower():
            return
        time.sleep(0.3)
    raise AssertionError(f"nao apareceu “{texto}”. Na janela: {tudo()[-900:]}")


def respondeu(texto, segundos=60):
    """Ate a resposta estar inteira: ela so vai para o arquivo da conversa no fim."""
    fim = time.time() + segundos
    while time.time() < fim:
        for arquivo in (PASTA / "conversas").glob("*.json"):
            try:
                if texto in arquivo.read_text(encoding="utf-8"):
                    time.sleep(0.6)
                    return
            except OSError:
                pass
        time.sleep(0.3)
    raise AssertionError(f"nao respondeu “{texto}”. Na janela: {tudo()[-600:]}")


def na_frente():
    """Chama o Navi pelo atalho, como ela faria."""
    if navi().Exists(0.5, 0.1) and ctypes.windll.user32.GetForegroundWindow() == navi().NativeWindowHandle:
        return
    aperta("ctrl", "shift", "espaco")
    assert navi().Exists(6, 0.2), "o atalho nao chamou o Navi"
    time.sleep(0.8)


def sossega():
    """Se a cena de antes deixou algo no meio, ela recusa e para."""
    for _ in range(4):
        botoes = [item for item, _ in auto.WalkControl(navi(), maxDepth=40) if item.ControlTypeName == "ButtonControl"]
        nomes = [item.Name for item in botoes]
        if "Não" in nomes:
            clica("Não")
        elif "Parar" in nomes:
            clica("Parar")
        else:
            return
        time.sleep(0.8)


def tudo():
    janela = navi()
    if not janela.Exists(0.5, 0.1):
        return ""
    partes = []
    for item, _ in auto.WalkControl(janela, maxDepth=40):
        partes.append(item.Name or "")
        try:
            partes.append(item.GetValuePattern().Value if item.ControlTypeName == "EditControl" else "")
        except Exception:
            pass
    return "\n".join(partes)


def cena(titulo):
    def guarda(faz):
        global legenda
        legenda = titulo
        inicio = time.time()
        try:
            na_frente()
            sossega()
            faz()
            notas.append(f"ok    {titulo} ({time.time() - inicio:.0f} s)")
        except Exception as erro:
            falhas.append(titulo)
            notas.append(f"FALHA {titulo}: {' '.join(str(erro).split())[:700]}")
            traceback.print_exc()
        print_da_tela(f"{len(notas):02}")
        print(notas[-1], flush=True)
        time.sleep(1.2)
    return guarda


def abre_o_navi():
    processo = subprocess.Popen([str(EXE)], env={**os.environ, "NAVI_SETTINGS": str(AJUSTES)})
    controle("Navi", "WindowControl", 20) if False else navi().Exists(20, 0.2)
    time.sleep(1.5)
    return processo


PASTA.mkdir(parents=True, exist_ok=True)
endereco = cerebro.abre()
# O terminal da maquina de teste nao e do Navi: fora do video.
for janela in auto.GetRootControl().GetChildren():
    if janela.ControlTypeName == "WindowControl" and "hosted-compute-agent" in janela.Name:
        ctypes.windll.user32.ShowWindow(janela.NativeWindowHandle, 6)
camera = threading.Thread(target=filma)
camera.start()
time.sleep(1)
processo = abre_o_navi()


@cena("1. A Bia abre o Navi pela primeira vez e escolhe a opção grátis")
def comeco():
    espera("Quem vai responder?")
    time.sleep(2.5)
    clica("Começar grátis")
    espera("Sua chave grátis do Gemini")
    espera("não mande nada sigiloso")
    time.sleep(2.5)


# A chave dela seria do Google. Aqui a IA e o cerebro.py, entao o endereco muda antes de ela colar a chave.
processo.kill()
processo.wait()
texto = AJUSTES.read_text(encoding="utf-8") if AJUSTES.exists() else ""
assert 'provider = "gemini"' in texto, texto
AJUSTES.write_text(texto + f'\n[endpoints]\ngemini = "{endereco}"\n' if "[endpoints]" not in texto
                   else texto.replace("[endpoints]", f'[endpoints]\ngemini = "{endereco}"'), encoding="utf-8")
processo = abre_o_navi()


@cena("2. Tudo pronto: ele mostra o que dá para pedir")
def exemplos():
    espera("Tudo pronto. Experimente:")
    time.sleep(2.5)


@cena("3. Ela se apresenta, e ele guarda na memória")
def apresenta():
    pede("oi! me chame de Bia, e prefiro respostas curtas")
    espera("Guardar na memória: Quer ser chamada de Bia")
    respondeu("Combinado, Bia!")


@cena("4. Pesquisa de verdade na internet, com o modelo forte")
def pesquisa():
    pede("qual o melhor fone bluetooth até 300 reais?")
    espera("Pensar melhor")
    espera("Pesquisar:", 60)
    espera("Ler:", 60)
    respondeu("Você vai usar mais no ônibus", 90)
    time.sleep(3)


@cena("5. Usa um site: ele pede antes, e abre um navegador separado")
def site():
    pede("abra openlibrary.org e procure Dom Casmurro")
    espera("Permitir nesta conversa")
    time.sleep(1.5)
    clica("Permitir nesta conversa")
    espera("Vai escrever em openlibrary.org", 60)
    time.sleep(1.5)
    clica("Permitir")
    respondeu("edições lá", 90)
    time.sleep(3)


@cena("6. Cria uma rotina só pedindo")
def cria():
    pede("crie a rotina modo foco, que abre o Notepad e o YouTube com lo-fi")
    espera("Criar rotina")
    espera("https://www.youtube.com/results")
    time.sleep(2)
    clica("Permitir")
    respondeu("é só dizer")


@cena("7. Diz “modo foco” e abre tudo na hora, sem gastar IA")
def foco():
    antes = len(cerebro.visto)
    pede("modo foco")
    espera("Abrir Notepad")
    assert auto.WindowControl(searchDepth=1, SubName="Notepad").Exists(12, 0.3), "o Notepad nao abriu"
    assert len(cerebro.visto) == antes, "perguntou para a IA"
    time.sleep(4)


@cena("8. Outro dia, outra conversa: ele lembra dela")
def lembra():
    aperta("ctrl", "n")
    pede("oi, lembra de mim?")
    respondeu("Claro, Bia!")


@cena("9. Ela liga o uso do computador nos ajustes")
def ajustes():
    aperta("ctrl", ",")
    clica("Ferramentas", None)
    espera("Pesquisar na internet")
    time.sleep(1.5)
    clica("Deixar a IA ver e usar este computador", None)
    time.sleep(1)
    aperta("esc")


def valor(item):
    try:
        return item.GetValuePattern().Value or ""
    except Exception:
        try:
            return item.GetTextPattern().DocumentRange.GetText(500) or ""
        except Exception:
            return ""


def escreveu():
    return any("Escrevi no Notepad" in arquivo.read_text(encoding="utf-8") for arquivo in (PASTA / "conversas").glob("*.json"))


@cena("10. Ele escreve num programa por ela, com permissão")
def escreve():
    aperta("ctrl", "n")
    pede("escreva no Notepad: comprar pão, leite e café")
    for _ in range(3):
        fim = time.time() + 25
        while time.time() < fim and "Permitir nesta conversa" not in tudo() and not escreveu():
            time.sleep(0.3)
        if escreveu():
            break
        time.sleep(1)
        clica("Permitir nesta conversa")
    respondeu("Escrevi no Notepad")
    bloco = auto.WindowControl(searchDepth=1, SubName="Notepad")
    achado = any("pão, leite e café" in (item.Name or "") or "pão, leite e café" in valor(item)
                 for item, _ in auto.WalkControl(bloco, maxDepth=12))
    assert achado, "o texto nao esta no Notepad"
    time.sleep(2.5)


@cena("11. O grátis de um modelo acaba: ele troca sozinho e avisa")
def limite():
    cerebro.acabou.add(cerebro.LEVE)
    aperta("ctrl", "n")
    pede("traduz: good morning, the meeting moved to 3pm")
    espera("Troquei de modelo")
    respondeu("Bom dia, a reunião mudou")
    time.sleep(2)


@cena("12. Acabou nos dois: ele diz isso com todas as letras")
def acabou_tudo():
    cerebro.acabou.add(cerebro.FORTE)
    aperta("ctrl", "n")
    pede("traduz: see you tomorrow")
    espera("acabou por hoje")
    time.sleep(2.5)


@cena("13. As conversas ficam guardadas, e dá para procurar")
def conversas():
    aperta("ctrl", "h")
    espera("Procurar nas conversas")
    time.sleep(1)
    caixa = controle("Procurar nas conversas", "EditControl").BoundingRectangle
    anda((caixa.left + caixa.right) // 2, (caixa.top + caixa.bottom) // 2)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    digita("soundcore")
    time.sleep(1.5)
    assert "me chame de Bia" in tudo(), tudo()[-600:]
    assert "traduz" not in tudo()
    time.sleep(1.5)


memoria = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {processo.pid}).WorkingSet64 / 1MB"],
                         capture_output=True, text=True).stdout.strip()
notas.append(f"memoria do Navi no fim: {memoria} MB")
processo.kill()
gravando = False
camera.join()
relatorio = "\n".join(notas) + "\n\nO que chegou na IA:\n" + "\n".join(cerebro.visto)
for arquivo in ("memoria.json", "rotinas.json"):
    if (PASTA / arquivo).exists():
        relatorio += f"\n\n{arquivo}:\n" + (PASTA / arquivo).read_text(encoding="utf-8")
(SAIDA / "relatorio.txt").write_text(relatorio, encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
print(relatorio)
sys.exit(1 if falhas else 0)
