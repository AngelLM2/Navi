"""A Bia abre o Navi pela primeira vez e usa num dia comum. Teclado e mouse de verdade, num Windows de verdade.

Cada passo confere o que apareceu na janela; o video e os prints ficam em `simulation/`.
"""

import ctypes
import json
import math
import os
import pathlib
import random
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


def mascote():
    return auto.WindowControl(searchDepth=1, Name="Navi, mascote")


def meio(janela):
    """O rosto dele: no canto de baixo da janelinha, que cresce com o balao."""
    caixa = janela.BoundingRectangle
    na_esquerda = caixa.left < ctypes.windll.user32.GetSystemMetrics(0) // 2
    return (caixa.left + 50 if na_esquerda else caixa.right - 50), caixa.bottom - 38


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
    processo = subprocess.Popen([str(EXE)], env={**os.environ, "NAVI_SETTINGS": str(AJUSTES), "NAVI_PROGRAMS": str(PROGRAMAS)})
    navi().Exists(20, 0.2)
    time.sleep(1.5)
    return processo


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
    clica("Começar grátis")
    espera("Sua chave grátis do Gemini")
    espera("não mande nada sigiloso")
    time.sleep(2.5)


# A chave dela seria do Google. Aqui a IA e o brain.py, entao o endereco muda antes de ela colar a chave.
processo.kill()
processo.wait()
texto = AJUSTES.read_text(encoding="utf-8") if AJUSTES.exists() else ""
assert 'provider = "gemini"' in texto, texto
texto = texto.replace("sleeps_after = 10", "sleeps_after = 1")
assert "sleeps_after = 1\n" in texto, texto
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


@cena("14. Sem uso, ele vira o mascote. Dá para arrastar para onde quiser")
def vira_mascote():
    aperta("esc")
    aperta("esc")
    assert mascote().Exists(6, 0.2), "o mascote nao apareceu"
    assert not navi().Exists(0.5, 0.1), "a janela continuou aberta"
    na_mao = ctypes.windll.user32.GetForegroundWindow()
    assert na_mao != mascote().NativeWindowHandle, "o mascote tomou o teclado"
    time.sleep(2)
    x, y = meio(mascote())
    anda(x, y)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    time.sleep(0.2)
    anda(210, 560)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    time.sleep(1.5)
    x, y = meio(mascote())
    assert abs(x - 210) < 60 and abs(y - 560) < 60, f"ele ficou em {x}, {y}"
    print_da_tela("14-arrastado")
    anda(x, y)
    ctypes.windll.user32.mouse_event(2, 0, 0, 0, 0)
    ctypes.windll.user32.mouse_event(4, 0, 0, 0, 0)
    assert navi().Exists(6, 0.2), "o clique nao abriu a janela"
    assert not mascote().Exists(0.5, 0.1), "ficaram os dois"


@cena("15. Ela liga o modo sem perguntas")
def sem_perguntas():
    aperta("ctrl", ",")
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
    aperta("ctrl", ",")
    clica("Geral", None)
    clica("Claude", None)
    clica("Meu plano do Claude", None)
    espera("Pronto. Usa o seu plano do Claude.")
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
    aperta("ctrl", ",")
    clica("Equipe", None)
    espera("Ligue mais de uma IA")
    time.sleep(1.5)
    janela = navi().BoundingRectangle
    assert janela.top >= 0, f"a janela saiu da tela: {janela}"
    anda((janela.left + janela.right) // 2, janela.bottom - 160)
    for _ in range(15):
        try:
            if controle("Gemini na equipe", None, 0.6).BoundingRectangle.bottom < janela.bottom - 30:
                break
        except AssertionError:
            pass
        auto.WheelDown(1)
        time.sleep(0.4)
    clica("Gemini na equipe", None)
    time.sleep(1.5)
    aperta("esc")
    aperta("ctrl", "n")
    pede("faça o Claude e o Gemini discutirem: plano mensal ou anual para o clube da loja?")
    espera("Conversa entre Claude Code e Gemini")
    respondeu("anual para quem já comprou**. Eu começaria assim", 90)
    assert "Gemini: Mensal: quem não conhece" in tudo(), tudo()[-900:]
    time.sleep(3)


@cena("19. O limite do plano acaba: um clique e outra IA continua")
def continua():
    (PROGRAMAS / "acabou").touch()
    pede("e o preço?")
    espera("O limite do seu plano do Claude acabou. Volta: 3pm.")
    time.sleep(2.5)
    print_da_tela("19-limite")
    clica("Continuar com Gemini")
    respondeu("R$ 59 por mês")
    espera("Agora quem responde é o Gemini")
    time.sleep(2)


@cena("20. As licenças do que vai dentro dele, num clique")
def licencas():
    aperta("ctrl", ",")
    clica("Geral", None)
    espera("Navi 3.")
    clica("Licenças")
    assert auto.WindowControl(searchDepth=1, SubName="licencas").Exists(12, 0.3), "o arquivo nao abriu"
    time.sleep(2)
    na_frente()
    aperta("esc")


@cena("21. Esquecido, ele dorme no canto dele")
def dorme():
    for _ in range(3):
        if mascote().Exists(1, 0.2):
            break
        aperta("esc")
    anda(700, 200)
    assert mascote().Exists(6, 0.2), "o mascote nao apareceu"
    time.sleep(70)


memoria = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {processo.pid}).WorkingSet64 / 1MB"],
                         capture_output=True, text=True).stdout.strip()
notas.append(f"memoria do Navi no fim: {memoria} MB")
processo.kill()
gravando = False
camera.join()
relatorio = "\n".join(notas) + "\n\nO que chegou na IA:\n" + "\n".join(brain.visto)
for arquivo in ("memoria.json", "rotinas.json", "uso.json"):
    if (PASTA / arquivo).exists():
        relatorio += f"\n\n{arquivo}:\n" + (PASTA / arquivo).read_text(encoding="utf-8")
(SAIDA / "relatorio.txt").write_text(relatorio, encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
print(relatorio)
sys.exit(1 if falhas else 0)
