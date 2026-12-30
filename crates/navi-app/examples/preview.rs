//! Draws the window without a screen, in the states that matter, into pictures:
//! `cargo run -p navi-app --example preview -- <folder>`. The colors, texts and sizes are the real ones.

use std::cell::RefCell;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use navi_app::ui::{
    AppWindow, ChipView, Exchange, FactView, MemoryView, PastView, PermissionView, Phase, Remedy, RoutineView,
    RoutinesView, ServerState, ServerView, SettingsView, Speech, ToolsView, VoiceModelView, VoiceView,
};
use navi_app::view;
use navi_core::ai::conversation::{Part, ToolUse, UseState};
use navi_core::theme::Rice;
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalSize, ModelRc, PhysicalSize, PlatformError, SharedString, VecModel};

thread_local! {
    static NOW: RefCell<Duration> = const { RefCell::new(Duration::ZERO) };
}

struct Screen(Rc<MinimalSoftwareWindow>);

impl Platform for Screen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }

    fn duration_since_start(&self) -> Duration {
        NOW.with_borrow(|now| *now)
    }
}

const SCALE: f32 = 2.0;
/// What shows around the window, for its corners to be seen.
const AROUND: usize = 48;
const WALL: [u8; 3] = [118, 132, 160];

struct Studio {
    screen: Rc<MinimalSoftwareWindow>,
    ui: AppWindow,
}

impl Studio {
    fn wait(&self, time: u64) {
        for _ in 0..time.div_ceil(20) {
            NOW.with_borrow_mut(|now| *now += Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
            let height = self.ui.get_wanted_height();
            let size = PhysicalSize::new((680.0 * SCALE) as u32, (height * SCALE).ceil() as u32);
            if self.screen.size() != size {
                self.screen.set_size(size);
                self.screen.dispatch_event(WindowEvent::Resized { size: LogicalSize::new(680.0, height) });
            }
            // As on a screen: some of the window is only made when it is about to be drawn.
            self.draw();
        }
    }

    fn draw(&self) -> Vec<PremultipliedRgbaColor> {
        let size = self.screen.size();
        let mut pixels = vec![PremultipliedRgbaColor::default(); (size.width * size.height) as usize];
        self.screen.request_redraw();
        self.screen.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, size.width as usize);
        });
        pixels
    }

    fn picture(&self, file: &Path) -> Result<(), Box<dyn Error>> {
        self.wait(600);
        let size = self.screen.size();
        let pixels = self.draw();
        let (width, height) = (size.width as usize, size.height as usize);
        let (whole_width, whole_height) = (width + 2 * AROUND, height + 2 * AROUND);
        let mut bytes = WALL.repeat(whole_width * whole_height);
        for (index, pixel) in pixels.iter().enumerate() {
            let at = 3 * ((index / width + AROUND) * whole_width + index % width + AROUND);
            for (byte, color) in bytes[at..at + 3].iter_mut().zip([pixel.red, pixel.green, pixel.blue]) {
                *byte = color + (u16::from(*byte) * u16::from(255 - pixel.alpha) / 255) as u8;
            }
        }
        let mut encoder = png::Encoder::new(std::fs::File::create(file)?, whole_width as u32, whole_height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header()?.write_image_data(&bytes)?;
        println!("{} {}x{}", file.display(), size.width, size.height);
        Ok(())
    }
}

fn exchange(question: &str, answer: &str) -> Exchange {
    let blocks = Rc::new(VecModel::default());
    view::show_answer(&[Part::Text(answer.into())], &blocks);
    Exchange {
        question: question.into(),
        blocks: ModelRc::from(blocks),
        waiting: answer.is_empty(),
        ..Exchange::default()
    }
}

fn settings(rice: &str) -> SettingsView {
    SettingsView {
        needs_key: true,
        has_key: true,
        key_place: "Cole a chave de API de Claude".into(),
        models: ModelRc::new(VecModel::from_iter([SharedString::from("Automático")])),
        models_note: "claude-haiku-5-5 responde no dia a dia e chama o claude-sonnet-5-6 no que é difícil. Ctrl+Enter vai direto para ele.".into(),
        about: "Paga pelo uso, direto na sua conta deles. Vê imagens.".into(),
        rice: rice.into(),
        hotkey: "Ctrl+Shift+Space".into(),
        ..SettingsView::default()
    }
}

const ANSWER: &str = "Dá, com o **PowerShell**:\n\n```powershell\nGet-ChildItem $HOME\\Downloads -File |\n    \
Sort-Object Length -Descending |\n    Select-Object -First 10 Name, Length\n```\n\n\
### O que ele faz\n\n1. Lista os arquivos de `Downloads`\n2. Põe os maiores primeiro\n3. Mostra só os 10 primeiros\n\n\
Quer que eu inclua as subpastas? Veja a [documentação](https://learn.microsoft.com).";

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).ok_or("where to?")?;
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Screen(screen.clone())))?;
    view::use_code_font();
    let ui = AppWindow::new()?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.set_providers(view::providers());
    ui.set_rices(view::rices());
    ui.set_look(view::look(Rice::find("blink")));
    ui.set_settings(settings("blink"));
    ui.show()?;
    screen.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let studio = Studio { screen, ui };
    let ui = &studio.ui;

    ui.set_ready(false);
    studio.picture(&folder.join("01-boas-vindas.png"))?;
    ui.set_welcome_step(1);
    ui.set_settings(SettingsView {
        has_key: false,
        provider: 2,
        key_place: "Cole a chave de API de Gemini".into(),
        about: "Tem uso grátis, com limite por dia. No grátis, o Google pode usar o que você envia para melhorar os produtos dele: não mande nada sigiloso. Vê imagens.".into(),
        problem: "Gemini recusou a chave. Confira se ela foi copiada inteira.".into(),
        ..settings("blink")
    });
    studio.picture(&folder.join("01-chave-gratis.png"))?;
    ui.set_settings(settings("blink"));
    ui.set_ready(true);
    studio.picture(&folder.join("02-experimente.png"))?;
    ui.set_started(true);
    studio.picture(&folder.join("02-parado.png"))?;
    ui.set_question(
        "Como acho os maiores arquivos da pasta Downloads? Quero ver os dez primeiros, do maior para o menor".into(),
    );
    studio.picture(&folder.join("03-escrevendo.png"))?;
    ui.set_question("".into());
    let chip = |label: &str, on, is_picture| ChipView { label: label.into(), on, is_picture };
    let chips =
        vec![chip("Texto selecionado (312 letras)", true, false), chip("Janela: Proposta.docx - Word", false, true)];
    ui.set_chips(ModelRc::new(VecModel::from(chips)));
    ui.set_can_speak(true);
    studio.picture(&folder.join("10-contexto.png"))?;
    ui.set_chips(ModelRc::default());
    ui.set_speech(Speech::Listening);
    ui.set_level(0.8);
    studio.picture(&folder.join("11-ouvindo.png"))?;
    ui.set_speech(Speech::None);

    let show = |exchanges: Vec<Exchange>, phase: Phase| {
        ui.set_exchanges(ModelRc::new(VecModel::from(exchanges)));
        ui.set_phase(phase);
        studio.wait(100);
        ui.invoke_follow();
    };
    let question = "Como acho os maiores arquivos da pasta Downloads?";
    show(vec![exchange(question, "")], Phase::Waiting);
    studio.picture(&folder.join("04-pensando.png"))?;
    show(vec![exchange(question, ANSWER)], Phase::Done);
    studio.picture(&folder.join("05-resposta.png"))?;
    for rice in ["tokyo-midnight", "diva-stage", "mocha-kawaii", "sakura-dawn", "matcha-garden"] {
        ui.set_look(view::look(Rice::find(rice)));
        studio.picture(&folder.join(format!("06-{rice}.png")))?;
    }
    ui.set_look(view::look(Rice::find("tokyo-midnight")));
    let failed = Exchange {
        problem: "Não consegui falar com Claude. Confira a internet.".into(),
        remedy: Remedy::Retry,
        waiting: false,
        ..exchange("E as subpastas?", "")
    };
    show(vec![exchange(question, ANSWER), exchange(question, ANSWER), failed], Phase::Failed);
    studio.picture(&folder.join("07-erro-e-rolagem.png"))?;

    let used = |id, title: &str, server: &str, state| {
        Part::Tool(ToolUse { id, title: title.into(), server: server.into(), state })
    };
    let blocks = Rc::new(VecModel::default());
    let parts = [
        Part::Text("Vou ver o que falta na proposta.".into()),
        used(1, "Ler a janela", "Navi", UseState::Done),
        used(2, "create_issue", "github", UseState::Refused),
        Part::Text("Faltam o prazo e o valor. Escrevo no documento?".into()),
        used(3, "Digitar", "Navi", UseState::Running),
    ];
    view::show_answer(&parts, &blocks);
    let working =
        Exchange { question: "Complete a proposta".into(), blocks: ModelRc::from(blocks), ..Exchange::default() };
    show(vec![working], Phase::Writing);
    studio.picture(&folder.join("12-ferramentas.png"))?;
    ui.set_permission(PermissionView {
        title: "Create issue".into(),
        server: "github".into(),
        arguments: "repo: AngelLM2/Navi\ntitle: Botão de login não funciona no Windows".into(),
        danger: "".into(),
        always: "Sempre permitir".into(),
    });
    ui.set_asking_permission(true);
    studio.picture(&folder.join("13-permissao.png"))?;
    ui.set_permission(PermissionView {
        title: "Clicar".into(),
        server: "Navi".into(),
        arguments: "element: 14".into(),
        danger: "Vai apertar “Enviar”.".into(),
        always: "".into(),
    });
    studio.picture(&folder.join("14-permissao-perigo.png"))?;
    ui.set_asking_permission(false);

    show(Vec::new(), Phase::Rest);
    ui.set_in_settings(true);
    ui.set_settings(settings("tokyo-midnight"));
    studio.picture(&folder.join("08-ajustes.png"))?;
    ui.set_settings(SettingsView {
        has_key: false,
        models: ModelRc::default(),
        problem: "Ctrl+Shift+Space já é o atalho de outro programa. Escolha outro nos ajustes.".into(),
        ..settings("tokyo-midnight")
    });
    studio.picture(&folder.join("09-ajustes-sem-chave.png"))?;

    ui.set_settings_tab(1);
    let model = |name: &str, about: &str, here, coming| VoiceModelView {
        name: name.into(),
        about: about.into(),
        here,
        chosen: here,
        coming,
        progress: 0.42,
        ..VoiceModelView::default()
    };
    ui.set_voice(VoiceView {
        models: ModelRc::new(VecModel::from(vec![
            model("Leve", "335 MB, até 0,8 GB de memória enquanto usa", true, false),
            model("Preciso", "1,4 GB, até 1,8 GB de memória enquanto usa", false, true),
        ])),
        languages: ModelRc::new(VecModel::from_iter(
            ["Português", "English", "Español", "Automático"].map(SharedString::from),
        )),
        ask_at_once: true,
        ..VoiceView::default()
    });
    studio.picture(&folder.join("15-ajustes-voz.png"))?;

    ui.set_settings_tab(2);
    let server = |name: &str, summary: &str, state, note: &str| ServerView {
        name: name.into(),
        summary: summary.into(),
        state,
        note: note.into(),
    };
    ui.set_tools(ToolsView {
        internet: true,
        browser: true,
        browser_name: "Brave".into(),
        skills: "comparar-opcoes, escrever, estudar, pesquisar, resolver-problema".into(),
        can_use_computer: true,
        computer: true,
        servers: ModelRc::new(VecModel::from(vec![
            server("github", "npx -y @modelcontextprotocol/server-github", ServerState::On, "26 ferramentas"),
            server("notion", "https://mcp.notion.com/mcp", ServerState::NeedsLogin, "precisa da sua conta"),
            server(
                "banco",
                "uvx mcp-server-sqlite --db-path dados.db",
                ServerState::Failed,
                "Não achei o programa “uvx” neste computador. Instale o uv.",
            ),
        ])),
        allowed: 3,
        problem: "".into(),
    });
    studio.picture(&folder.join("16-ajustes-ferramentas.png"))?;

    ui.set_settings_tab(3);
    let fact = |id, text: &str| FactView { id, text: text.into() };
    ui.set_memory(MemoryView {
        on: true,
        facts: ModelRc::new(VecModel::from(vec![
            fact(1, "Quer ser chamada de Bia"),
            fact(2, "Estuda administração à noite e trabalha numa loja de roupas"),
            fact(3, "Prefere respostas curtas, com exemplos"),
        ])),
        keeps: true,
        past: 12,
        most: 300,
        problem: "".into(),
    });
    studio.picture(&folder.join("17-ajustes-memoria.png"))?;

    ui.set_settings_tab(4);
    let routine = |name: &str, does: &str| RoutineView { name: name.into(), does: does.into() };
    ui.set_routines(RoutinesView {
        routines: ModelRc::new(VecModel::from(vec![
            routine("começar o dia", "Abre https://mail.google.com, Spotify. Pergunta “quais as notícias de hoje?”."),
            routine("modo foco", "Abre https://www.youtube.com/results?search_query=lo-fi."),
        ])),
        problem: "".into(),
    });
    studio.picture(&folder.join("18-ajustes-rotinas.png"))?;

    ui.set_in_settings(false);
    ui.set_in_history(true);
    let past = |title: &str, when: &str| PastView { id: "1".into(), title: title.into(), when: when.into() };
    ui.set_past(ModelRc::new(VecModel::from(vec![
        past("Qual o melhor celular até 1500 reais?", "há 12 min"),
        past("Como peço reembolso de um voo cancelado?", "09:14"),
        past("Traduza este e-mail e escreva uma resposta educada dizendo que eu aceito", "ontem"),
        past("me explica juros compostos", "18/12"),
    ])));
    studio.picture(&folder.join("19-conversas.png"))?;
    Ok(())
}
