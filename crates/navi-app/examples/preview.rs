//! Draws the window without a screen, in the states that matter, into pictures:
//! `cargo run -p navi-app --example preview -- <folder> [part of a name]`. The colors, texts and sizes are the
//! real ones; with a part of a name, only the pictures that have it are drawn.

use std::cell::RefCell;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use navi_app::ui::{
    AccessView, AppWindow, ChipView, Exchange, FactView, GuardView, GuideView, GuideWindow, GuidesView, LessonView,
    MarkView, MarkWindow, MemberState, MemberView, MemoryView, MeterView, MindsView, Mood, OfferView, PastView,
    PermissionView, PetView, PetWindow, Phase, PlaceView, PointWindow, ProjectView, ProjectsView, ReaderWindow, Remedy,
    RoutineView, RoutinesView, ServerState, ServerView, SettingsView, Speech, StageView, ToolsView, VoiceModelView,
    VoiceView, WakeView, WordView, WorkState, WorkView,
};
use navi_app::view;
use navi_core::ai::conversation::{Part, ToolUse, UseState};
use navi_core::code::snapshot::{Changes, Snapshot};
use navi_core::theme::Rice;
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{
    ComponentHandle, LogicalPosition, LogicalSize, ModelRc, PhysicalSize, PlatformError, SharedString, VecModel,
};

thread_local! {
    static NOW: RefCell<Duration> = const { RefCell::new(Duration::ZERO) };
}

/// The screen of the last window that was made.
type Last = Rc<RefCell<Option<Rc<MinimalSoftwareWindow>>>>;

struct Screens(Last);

impl Platform for Screens {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.0.replace(Some(screen.clone()));
        Ok(screen)
    }

    fn duration_since_start(&self) -> Duration {
        NOW.with_borrow(|now| *now)
    }
}

const SCALE: f32 = 2.0;
/// What shows around the window, for its corners to be seen.
const AROUND: usize = 48;
const WALL: [u8; 3] = [118, 132, 160];

struct Studio<W> {
    screen: Rc<MinimalSoftwareWindow>,
    ui: W,
    /// How large the window wants to be.
    size: fn(&W) -> (f32, f32),
}

impl<W> Studio<W> {
    fn wait(&self, time: u64) {
        for _ in 0..time.div_ceil(20) {
            NOW.with_borrow_mut(|now| *now += Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
            let (width, height) = (self.size)(&self.ui);
            let size = PhysicalSize::new((width * SCALE) as u32, (height * SCALE).ceil() as u32);
            if self.screen.size() != size {
                self.screen.set_size(size);
                self.screen.dispatch_event(WindowEvent::Resized { size: LogicalSize::new(width, height) });
            }
            // As on a screen: some of the window is only made when it is about to be drawn.
            self.draw();
        }
    }

    fn click(&self, x: f32, y: f32) {
        let (position, button) = (LogicalPosition::new(x, y), PointerEventButton::Left);
        self.screen.dispatch_event(WindowEvent::PointerPressed { position, button });
        self.wait(40);
        self.screen.dispatch_event(WindowEvent::PointerReleased { position, button });
        self.screen.dispatch_event(WindowEvent::PointerExited);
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
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        if std::env::args().nth(2).is_some_and(|wanted| !name.contains(&wanted)) {
            // Where the mouse and the time are still matters for the next ones.
            self.wait(40);
            return Ok(());
        }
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
        version: env!("CARGO_PKG_VERSION").into(),
        rice: rice.into(),
        hotkey: "Ctrl+Shift+Space".into(),
        ..SettingsView::default()
    }
}

fn offers(names: &[(&str, &str)]) -> ModelRc<OfferView> {
    let offers = names.iter().map(|(id, name)| OfferView { id: (*id).into(), name: (*name).into() });
    ModelRc::new(VecModel::from_iter(offers))
}

/// Who answers, and the others that are on.
fn minds(members: Vec<MemberView>) -> MindsView {
    MindsView {
        members: ModelRc::new(VecModel::from(members)),
        plans: ModelRc::new(VecModel::from(vec![
            member("claude-code", "Claude", "seu plano", "O Claude Code está aqui. Falta entrar na sua conta.", MemberState::NeedsLogin),
            member("codex", "ChatGPT", "seu plano", "Precisa do Codex, o programa deles. Não achei ele aqui.", MemberState::NeedsProgram),
        ])),
        signs_in: true,
        free_terms: navi_core::ai::provider::Provider::Gemini.terms().into(),
        models: ModelRc::new(VecModel::from_iter([SharedString::from("Automático")])),
        models_note: "claude-haiku-5-5 responde no dia a dia e chama o claude-sonnet-5-6 no que é difícil. Ctrl+Enter vai direto para ele.".into(),
        about: "Você paga à empresa pelo que usar, na sua conta com ela. Vê imagens.".into(),
        ..MindsView::default()
    }
}

const ANSWER: &str = "Dá, com o **PowerShell**:\n\n```powershell\nGet-ChildItem $HOME\\Downloads -File |\n    \
Sort-Object Length -Descending |\n    Select-Object -First 10 Name, Length\n```\n\n\
### O que ele faz\n\n1. Lista os arquivos de `Downloads`\n2. Põe os maiores primeiro\n3. Mostra só os 10 primeiros\n\n\
Quer que eu inclua as subpastas? Veja a [documentação](https://learn.microsoft.com).";

fn access() -> AccessView {
    let voices = ["Automática, pela língua do texto", "Maria, português", "Daniel, português", "Zira, inglês"];
    AccessView {
        reads: true,
        voices: ModelRc::new(VecModel::from_iter(voices.map(SharedString::from))),
        speed: "1,25×".into(),
        hotkey: "Win+Alt+L".into(),
        uses_computer: true,
        ..AccessView::default()
    }
}

/// What shows while it reads aloud, and what shows where to click.
fn reading(folder: &Path, last: &Last) -> Result<(), Box<dyn Error>> {
    let ui = ReaderWindow::new()?;
    let screen = last.take().ok_or("no screen")?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.set_look(view::look(Rice::find("blink")));
    ui.show()?;
    let studio = Studio { screen, ui, size: |ui: &ReaderWindow| (ui.get_wanted_width(), ui.get_wanted_height()) };
    let ui = &studio.ui;
    studio.picture(&folder.join("60-leitura.png"))?;
    ui.set_paused(true);
    ui.set_speed("1,25×".into());
    ui.set_caption("Se chover, a feira passa para o domingo, e as barracas de fruta ficam na quadra da escola.".into());
    studio.picture(&folder.join("61-leitura-frase.png"))?;
    ui.set_look(view::look(Rice::find("sakura-dawn")));
    ui.set_paused(false);
    studio.picture(&folder.join("62-leitura-clara.png"))?;

    let ui = MarkWindow::new()?;
    let screen = last.take().ok_or("no screen")?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.show()?;
    let line = |x: f32, y: f32, width: f32| MarkView { x, y, width, height: 24.0 };
    ui.set_lines(ModelRc::new(VecModel::from(vec![line(40.0, 30.0, 420.0), line(40.0, 62.0, 300.0)])));
    ui.set_has_word(true);
    ui.set_word(line(130.0, 30.0, 84.0));
    let studio = Studio { screen, ui, size: |_: &MarkWindow| (520.0, 120.0) };
    studio.picture(&folder.join("63-marcas.png"))?;

    let ui = PointWindow::new()?;
    let screen = last.take().ok_or("no screen")?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.show()?;
    let studio = Studio { screen, ui, size: |_: &PointWindow| (160.0, 76.0) };
    studio.picture(&folder.join("64-onde-clicar.png"))
}

/// The bar of a lesson: while it is recorded, and while somebody is taken through it.
fn lesson(folder: &Path, last: &Last) -> Result<(), Box<dyn Error>> {
    let ui = GuideWindow::new()?;
    let screen = last.take().ok_or("no screen")?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.set_look(view::look(Rice::find("blink")));
    ui.show()?;
    let studio = Studio { screen, ui, size: |ui: &GuideWindow| (ui.get_wanted_width(), ui.get_wanted_height()) };
    let ui = &studio.ui;
    ui.set_recording(true);
    ui.set_first(true);
    ui.set_line("Gravando".into());
    ui.set_caption("Faça a tarefa do seu jeito, com calma".into());
    ui.set_note("Eu anoto cada clique pelo nome. Senha eu não vejo.".into());
    studio.picture(&folder.join("70-aula-comeca.png"))?;
    ui.set_first(false);
    ui.set_line("4 passos".into());
    ui.set_last("Escreva em “Buscar” e aperte Enter".into());
    ui.set_caption("".into());
    ui.set_note("".into());
    studio.picture(&folder.join("70-aula-gravando.png"))?;
    ui.set_paused(true);
    ui.set_caption("Pausado".into());
    ui.set_note("O que você fizer agora não entra na aula.".into());
    studio.picture(&folder.join("70-aula-pausada.png"))?;
    ui.set_recording(false);
    ui.set_paused(false);
    ui.set_first(true);
    ui.set_line("1 de 6".into());
    ui.set_caption("Abra o site loja.com/painel".into());
    ui.set_note("".into());
    ui.set_help("Abrir para mim".into());
    ui.set_can_speak(true);
    studio.picture(&folder.join("71-aula-abra.png"))?;
    ui.set_first(false);
    ui.set_line("3 de 6".into());
    ui.set_part(0.33);
    ui.set_caption("".into());
    ui.set_help("".into());
    ui.set_next("Pular".into());
    studio.picture(&folder.join("71-aula-ensinando.png"))?;
    ui.set_caption("Clique em “Exportar”".into());
    ui.set_note("Ainda não achei, e continuo procurando. Se a página está abrindo, espere. Se você entrou em outra, volte pela seta do navegador.".into());
    ui.set_help("Abrir a página de novo".into());
    ui.set_next("Já fiz".into());
    ui.set_speaks(true);
    ui.set_look(view::look(Rice::find("sakura-dawn")));
    studio.picture(&folder.join("71-aula-perdida.png"))?;
    // For who sees badly.
    ui.set_larger(1.5);
    ui.set_caption("Faça o que o círculo mostra".into());
    ui.set_note("Eu passo sozinho para o próximo. Sem pressa.".into());
    ui.set_help("".into());
    ui.set_next("Pular".into());
    studio.picture(&folder.join("71-aula-letras-grandes.png"))?;
    ui.set_larger(1.0);
    ui.set_over(true);
    ui.set_caption("Pronto! Você fez tudo.".into());
    ui.set_note("Quando quiser rever, é só pedir de novo.".into());
    studio.picture(&folder.join("71-aula-fim.png"))
}

/// The page of the lessons.
fn lessons(ui: &AppWindow, studio: &Studio<AppWindow>, folder: &Path) -> Result<(), Box<dyn Error>> {
    ui.set_in_guides(true);
    let some =
        GuidesView { can: true, does: true, arrivals: true, can_speak: true, opens: true, ..GuidesView::default() };
    ui.set_guides(some.clone());
    studio.picture(&folder.join("72-aulas-nenhuma.png"))?;
    let guide = |name: &str, about: &str, mine| GuideView { name: name.into(), about: about.into(), mine, step: 0 };
    let list = ModelRc::new(VecModel::from(vec![
        guide("Baixar o relatório do mês", "6 passos em loja.com", true),
        GuideView {
            step: 4,
            ..guide("Marcar consulta pelo site do posto", "9 passos em saude.recife.pe.gov.br. Feita por Bia", false)
        },
        guide("Lançar a nota no sistema", "14 passos em SistemaLoja, Excel", true),
    ]));
    ui.set_guides(GuidesView {
        guides: list.clone(),
        said: "Guardei neste computador. Aqui, é só pedir “me ensina a baixar o relatório do mês”. Para outra pessoa, clique em Mandar.".into(),
        ..some.clone()
    });
    studio.picture(&folder.join("72-aulas.png"))?;
    let came = GuidesView {
        guides: list.clone(),
        has_received: true,
        received: guide("Pagar a conta de luz", "8 passos em neoenergia.com. Feita por Bia", false),
        secrets: "neoenergia.com".into(),
        ..some.clone()
    };
    ui.set_guides(came.clone());
    studio.picture(&folder.join("73-aula-chegou.png"))?;
    ui.set_guides(GuidesView {
        received: guide("Liberar o Pix", "3 passos em PowerShell. Feita por Suporte", false),
        secrets: "".into(),
        warning: "Esta aula mexe em comandos do Windows. É assim que muitos golpes começam: um comando colado pode entregar o computador inteiro.".into(),
        ..came
    });
    studio.picture(&folder.join("73-aula-golpe.png"))?;

    let stage = |say: &str, place: &str| StageView {
        say: say.into(),
        hint: say.into(),
        place: place.into(),
        ..StageView::default()
    };
    ui.set_stages(ModelRc::new(VecModel::from(vec![
        stage("Abra o site loja.com/painel", "loja.com"),
        StageView { secret: true, ..stage("Preencha “Senha”. O Navi não vê o que você escreve aí", "") },
        stage("Clique em “Pedidos”", ""),
        StageView { typed: "dezembro".into(), ..stage("Escreva em “Buscar” e aperte Enter", "") },
        StageView { can_any: true, ..stage("Clique em “Relatório de dezembro”", "") },
        StageView { nameless: true, ..stage("Clique aqui", "") },
        StageView { twins: 2, ..stage("Clique em “Baixar”", "") },
        StageView { carried: "Ana Souza, conta 12345-6".into(), ..stage("Escolha a sua conta", "") },
    ])));
    ui.set_guide_name("Baixar o relatório do mês".into());
    ui.set_guide_by("Ana".into());
    ui.set_guides(GuidesView { drafting: true, guides: list, replaces: true, ..some });
    studio.picture(&folder.join("74-aula-confira.png"))?;
    for _ in 0..30 {
        let (position, delta_x, delta_y) = (LogicalPosition::new(340.0, 400.0), 0.0, -60.0);
        studio.screen.dispatch_event(WindowEvent::PointerScrolled { position, delta_x, delta_y });
        studio.wait(20);
    }
    studio.picture(&folder.join("74-aula-confira-fim.png"))?;
    ui.set_in_guides(false);
    Ok(())
}

/// The character by itself, in what it may be doing.
fn pets(folder: &Path, last: &Last) -> Result<(), Box<dyn Error>> {
    let ui = PetWindow::new()?;
    let screen = last.take().ok_or("no screen")?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.set_look(view::look(Rice::find("blink")));
    ui.show()?;
    let studio = Studio { screen, ui, size: |ui: &PetWindow| (ui.get_wanted_width(), ui.get_wanted_height()) };
    let ui = &studio.ui;
    studio.picture(&folder.join("30-mascote.png"))?;
    ui.set_asleep(true);
    ui.set_mood(Mood::Idle);
    studio.wait(3500);
    studio.picture(&folder.join("31-mascote-dormindo.png"))?;
    ui.set_at_left(true);
    studio.wait(4400);
    studio.picture(&folder.join("31-mascote-dormindo-esquerda.png"))?;
    ui.set_asleep(false);
    ui.set_mood(Mood::Thinking);
    ui.set_balloon("Repetir: Cadastrar clientes, 7 de 20, digitar".into());
    studio.picture(&folder.join("32-mascote-trabalhando.png"))?;
    ui.set_at_left(false);
    ui.set_mood(Mood::Happy);
    ui.set_alone(true);
    ui.set_balloon("Pronto: cadastrei os 20 clientes. Dois estavam sem telefone, a Ana Lima e o Rui Dias, e deixei o campo vazio neles.".into());
    studio.picture(&folder.join("33-mascote-terminou.png"))?;
    ui.set_look(view::look(Rice::find("sakura-dawn")));
    ui.set_balloon("".into());
    // A warning of the guard, with the real site to go to, and without one.
    ui.set_serious(true);
    ui.set_mood(Mood::Curious);
    ui.set_hush("Não avisar aqui".into());
    ui.set_act("Abrir o site oficial".into());
    ui.set_balloon(
        "Cuidado: este site parece o Itaú, mas o endereço não é o oficial. O de verdade é itau.com.br.".into(),
    );
    studio.picture(&folder.join("36-mascote-golpe.png"))?;
    ui.set_act("".into());
    ui.set_hush("Eu uso, não avisar".into());
    ui.set_balloon("O AnyDesk deixa outra pessoa mexer neste computador. Banco e suporte de verdade não pedem isso por mensagem nem por telefone.".into());
    ui.set_larger(1.5);
    studio.picture(&folder.join("36-mascote-golpe-letra-maior.png"))?;
    ui.set_larger(1.0);
    ui.set_hush("".into());
    ui.set_serious(false);
    ui.set_balloon("".into());
    ui.set_listening(true);
    ui.set_mood(Mood::Surprised);
    ui.set_level(0.8);
    studio.picture(&folder.join("34-mascote-ouvindo.png"))?;
    ui.set_listening(false);
    ui.set_mood(Mood::Idle);
    ui.set_hears(true);
    studio.picture(&folder.join("35-mascote-atento.png"))?;
    Ok(())
}

fn member(id: &str, name: &str, how: &str, note: &str, state: MemberState) -> MemberView {
    MemberView { id: id.into(), name: name.into(), how: how.into(), note: note.into(), state, ..MemberView::default() }
}

fn meters() -> ModelRc<MeterView> {
    let meter = |name: &str, used, note: &str| MeterView { name: name.into(), used, note: note.into() };
    ModelRc::new(VecModel::from(vec![
        meter("5 horas", 0.42, "42% usado, volta às 18:00"),
        meter("Semana", 0.91, "91% usado, volta sexta às 09:00"),
    ]))
}

/// Working in a project, from choosing it to what changed.
fn projects(
    studio: &Studio<AppWindow>,
    folder: &Path,
    show: &dyn Fn(Vec<Exchange>, Phase),
) -> Result<(), Box<dyn Error>> {
    let ui = &studio.ui;
    show(Vec::new(), Phase::Rest);
    ui.set_in_projects(true);
    studio.picture(&folder.join("24-projetos-vazio.png"))?;
    let project = |name: &str, place: &str, check: &str, here| ProjectView {
        name: name.into(),
        folder: place.into(),
        check: check.into(),
        here,
    };
    let names = |names: &[&str]| ModelRc::new(VecModel::from_iter(names.iter().map(|name| SharedString::from(*name))));
    ui.set_projects(ProjectsView {
        projects: ModelRc::new(VecModel::from(vec![
            project("loja-da-bia", "C:\\Users\\Bia\\Projetos\\loja-da-bia", "npm test", true),
            project("tcc", "C:\\Users\\Bia\\Documents\\Faculdade\\tcc", "", false),
        ])),
        makers: names(&["Automático", "Claude Code", "Codex", "Gemini"]),
        reviewers: names(&["Automático: outra IA, se houver", "Ninguém", "Claude Code", "Codex"]),
        plan_first: true,
        who: "Claude Code faz, Codex revisa".into(),
        ..ProjectsView::default()
    });
    ui.set_project("loja-da-bia".into());
    studio.picture(&folder.join("24-projetos.png"))?;
    ui.set_in_projects(false);
    studio.picture(&folder.join("25-projeto-aberto.png"))?;

    let line = |id, title: &str, server: &str, state| {
        Part::Tool(ToolUse { id, title: title.into(), server: server.into(), ..ToolUse::new(state) })
    };
    let text = |text: &str| Part::Text(text.into());
    let plan = "1. O menu ganha um botão de lua e sol, no canto direito\n2. A escolha fica guardada no navegador da pessoa\n3. Mudam `index.html`, `css/tema.css` e um `js/tema.js` novo\n4. Para conferir: abrir o site, trocar o tema e recarregar";
    let drawn = |parts: &[Part]| {
        let blocks = Rc::new(VecModel::default());
        view::show_answer(parts, &blocks);
        Exchange {
            question: "Coloca um tema escuro no site".into(),
            blocks: ModelRc::from(blocks),
            ..Exchange::default()
        }
    };
    let planned = [line(1, "Ler o projeto e planejar", "Claude Code", UseState::Done), text(plan)];
    show(vec![drawn(&planned[..1])], Phase::Writing);
    ui.set_permission(PermissionView {
        title: "Fazer este plano?".into(),
        server: "loja-da-bia".into(),
        arguments: view::spoken(plan).into(),
        prose: true,
        yes: "Fazer".into(),
        ..PermissionView::default()
    });
    ui.set_asking_permission(true);
    studio.picture(&folder.join("25-plano.png"))?;
    ui.set_asking_permission(false);

    // Real changes, of a real folder.
    let room = std::env::temp_dir().join(format!("navi-preview-{}", std::process::id()));
    let shop = room.join("loja-da-bia");
    std::fs::create_dir_all(shop.join("css"))?;
    std::fs::write(
        shop.join("index.html"),
        "<nav>\n  <a href=\"/\">Loja da Bia</a>\n  <a href=\"/novidades\">Novidades</a>\n</nav>\n",
    )?;
    std::fs::write(shop.join("css/tema.css"), "body {\n  background: white;\n  color: #222;\n}\n")?;
    let before = Snapshot::take(&shop, &room.join("antes.pack"))?;
    std::fs::create_dir_all(shop.join("js"))?;
    std::fs::write(
        shop.join("index.html"),
        "<nav>\n  <a href=\"/\">Loja da Bia</a>\n  <a href=\"/novidades\">Novidades</a>\n  <button id=\"tema\" aria-label=\"Trocar o tema\"></button>\n</nav>\n<script src=\"js/tema.js\"></script>\n",
    )?;
    std::fs::write(
        shop.join("css/tema.css"),
        "body {\n  background: var(--fundo, white);\n  color: var(--texto, #222);\n}\n",
    )?;
    std::fs::write(
        shop.join("js/tema.js"),
        "const botao = document.querySelector('#tema')\nbotao.onclick = () => trocar()\n",
    )?;
    let mut changes = before.finish(&room.join("mudancas"))?;
    let mut parts = planned.to_vec();
    parts.extend([
        line(2, "Fazer", "Claude Code", UseState::Done),
        line(3, "Conferir com npm test", "loja-da-bia", UseState::Done),
        line(4, "Revisar", "Codex", UseState::Done),
        Part::Said {
            who: "Codex".into(),
            text: "O tema volta ao claro quando a página recarrega: falta ler a escolha guardada em `js/tema.js`."
                .into(),
        },
        line(5, "Consertar", "Claude Code", UseState::Running),
    ]);
    if let Some(Part::Tool(last)) = parts.last_mut() {
        last.doing = "Mudar js/tema.js".into();
    }
    show(vec![drawn(&parts[2..])], Phase::Writing);
    studio.picture(&folder.join("25-trabalhando.png"))?;

    let kept = changes.clone();
    ui.on_changed_lines(move |_, _, file| view::lines(&kept.lines(file as usize)));
    let finished = |changes: &Changes| {
        drawn(&[
            text("O site tem tema claro e escuro, e lembra da escolha da pessoa. O botão fica no menu, à direita."),
            Part::Changed(changes.clone()),
        ])
    };
    show(vec![finished(&changes)], Phase::Done);
    studio.wait(300);
    studio.click(200.0, 363.0);
    studio.picture(&folder.join("26-o-que-mudou.png"))?;
    let _ = changes.undo(None);
    show(vec![finished(&changes)], Phase::Done);
    studio.picture(&folder.join("26-desfeito.png"))?;
    changes.waits = true;
    show(vec![finished(&changes)], Phase::Done);
    studio.picture(&folder.join("26-numa-copia.png"))?;
    std::fs::remove_dir_all(&room)?;

    ui.set_project("".into());
    let work = |name: &str, state| WorkView { at: 0, name: name.into(), state };
    ui.set_works(ModelRc::new(VecModel::from(vec![
        work("loja-da-bia", WorkState::Goes),
        work("tcc", WorkState::Asks),
        work("api", WorkState::Done),
    ])));
    show(vec![exchange("Que horas abre o mercado hoje?", "Hoje é feriado: abre das **8h às 14h**.")], Phase::Done);
    studio.picture(&folder.join("27-ao-lado.png"))?;
    ui.set_works(ModelRc::default());
    show(Vec::new(), Phase::Rest);
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args().nth(1).ok_or("where to?")?;
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder)?;
    let last = Last::default();
    slint::platform::set_platform(Box::new(Screens(last.clone())))?;
    view::use_code_font();
    pets(folder, &last)?;
    reading(folder, &last)?;
    lesson(folder, &last)?;
    let ui = AppWindow::new()?;
    let screen = last.take().ok_or("no screen")?;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: SCALE });
    ui.set_rices(view::rices());
    ui.set_look(view::look(Rice::find("blink")));
    ui.set_settings(settings("blink"));
    ui.set_minds(minds(Vec::new()));
    ui.set_access(access());
    ui.set_guides(GuidesView { can: true, ..GuidesView::default() });
    ui.show()?;
    screen.dispatch_event(WindowEvent::WindowActiveChanged(true));
    let studio = Studio { screen, ui, size: |ui: &AppWindow| (680.0, ui.get_wanted_height()) };
    let ui = &studio.ui;

    ui.set_ready(false);
    studio.picture(&folder.join("01-boas-vindas.png"))?;
    ui.set_welcome_step(1);
    studio.picture(&folder.join("01-chave-gratis.png"))?;
    ui.set_welcome_step(2);
    studio.picture(&folder.join("01-qualquer-chave.png"))?;
    ui.set_minds(MindsView {
        who: "Gemini".into(),
        who_note: "Hoje: 3 pedidos, 4,1 mil tokens.".into(),
        said: "De quem é essa chave? Mais de uma empresa usa chaves assim, e eu só mostro a sua para a dona dela."
            .into(),
        candidates: offers(&[
            ("openai", "OpenAI"),
            ("deepseek", "DeepSeek"),
            ("kimi", "Kimi"),
            ("minimax", "MiniMax"),
            ("outra", "Outra"),
        ]),
        ..minds(Vec::new())
    });
    studio.picture(&folder.join("01-de-quem-e.png"))?;
    ui.set_minds(minds(Vec::new()));
    ui.set_welcome_step(3);
    studio.picture(&folder.join("01-meu-plano.png"))?;
    ui.set_welcome_step(4);
    ui.set_minds(MindsView {
        said: "O Ollama não está rodando aqui. Instale pela página dele, abra, e tente de novo.".into(),
        trouble: true,
        ..minds(Vec::new())
    });
    studio.picture(&folder.join("01-no-meu-pc.png"))?;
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
    let chips = vec![chip("Seleção (312 letras)", true, false), chip("Janela: Proposta.docx - Word", false, true)];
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
        problem: "Claude não respondeu. Confira a sua internet.".into(),
        remedy: Remedy::Retry,
        waiting: false,
        ..exchange("E as subpastas?", "")
    };
    show(vec![exchange(question, ANSWER), exchange(question, ANSWER), failed], Phase::Failed);
    studio.picture(&folder.join("07-erro-e-rolagem.png"))?;

    let used = |id, title: &str, server: &str, state| {
        Part::Tool(ToolUse { id, title: title.into(), server: server.into(), ..ToolUse::new(state) })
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
    let said = |who: &str, text: &str| Part::Said { who: who.into(), text: text.into() };
    let mut repeating = ToolUse { title: "Repetir: Cadastrar clientes".into(), ..ToolUse::new(UseState::Running) };
    repeating.doing = "7 de 20, digitar".into();
    let blocks = Rc::new(VecModel::default());
    let parts = [
        used(1, "Conversa entre GPT e Claude Code", "Equipe", UseState::Done),
        said("GPT", "Eu começaria pelo **plano mensal**: o anual assusta quem ainda não conhece a loja."),
        said(
            "Claude Code",
            "Discordo em parte. O mensal traz gente, mas o anual paga o estoque de dezembro:\n\n- mensal para quem chega\n- anual com 2 meses grátis para quem já comprou",
        ),
        Part::Text(
            "Os dois concordam no mensal para quem chega. Eu faria assim, e testaria o anual só com clientes antigos."
                .into(),
        ),
        Part::Tool(repeating),
    ];
    view::show_answer(&parts, &blocks);
    let talking = Exchange {
        question: "Faça o GPT e o Claude discutirem: plano mensal ou anual?".into(),
        blocks: ModelRc::from(blocks),
        ..Exchange::default()
    };
    show(vec![talking], Phase::Writing);
    ui.set_tools(ToolsView { trust: 2, ..ToolsView::default() });
    studio.picture(&folder.join("20-equipe-conversando.png"))?;
    ui.set_tools(ToolsView::default());
    let over = Exchange {
        problem: "O limite do seu plano do Claude acabou. Volta às 15h.".into(),
        remedy: Remedy::Other,
        waiting: false,
        ..exchange("E o preço?", "")
    };
    ui.set_other("Gemini".into());
    show(vec![over], Phase::Failed);
    studio.picture(&folder.join("21-limite.png"))?;
    ui.set_permission(PermissionView {
        title: "Create issue".into(),
        server: "github".into(),
        arguments: "repo: AngelLM2/Navi\ntitle: Botão de login não funciona no Windows".into(),
        danger: "".into(),
        always: "Sempre permitir".into(),
        yes: "Permitir".into(),
        prose: false,
    });
    ui.set_asking_permission(true);
    studio.picture(&folder.join("13-permissao.png"))?;
    ui.set_permission(PermissionView {
        title: "Clicar".into(),
        server: "Navi".into(),
        danger: "Vai apertar “Enviar” em Ana Lima - WhatsApp.".into(),
        yes: "Permitir".into(),
        ..PermissionView::default()
    });
    studio.picture(&folder.join("14-permissao-perigo.png"))?;
    ui.set_asking_permission(false);
    projects(&studio, folder, &show)?;

    show(Vec::new(), Phase::Rest);
    ui.set_update(navi_app::ui::UpdateView {
        can: true,
        mode: 0,
        said: "É a mais nova.".into(),
        ready: false,
        busy: false,
    });
    ui.set_settings_tab(0);
    ui.set_in_settings(true);
    ui.set_settings(settings("tokyo-midnight"));
    let mut claude = member("claude", "Claude", "chave", "Hoje: 31 pedidos, 212 mil tokens.", MemberState::Ready);
    claude.answers = true;
    let left = offers(&[
        ("claude-code", "Meu plano do Claude"),
        ("codex", "Meu plano do ChatGPT"),
        ("groq", "Groq (achei a chave)"),
        ("gemini", "Gemini, grátis"),
        ("ollama", "Ollama, no meu PC"),
    ]);
    ui.set_minds(MindsView { offers: left.clone(), ..minds(vec![claude.clone()]) });
    studio.picture(&folder.join("08-ajustes.png"))?;
    ui.set_minds(MindsView {
        offers: left,
        said: "É uma chave Groq. Testando só lá…".into(),
        testing: true,
        ..minds(vec![claude])
    });
    studio.picture(&folder.join("08-ajustes-testando.png"))?;

    let mut plan = member("claude-code", "Claude", "seu plano", "Pronto, pelo Claude Code.", MemberState::Ready);
    plan.meters = meters();
    plan.answers = true;
    ui.set_minds(MindsView {
        about: "Usa o limite do seu plano do Claude, sem cobrar por uso. Vê imagens.".into(),
        models: ModelRc::new(VecModel::from_iter([SharedString::from("O padrão do plano")])),
        models_note: "".into(),
        offers: offers(&[("ollama", "Ollama, no meu PC")]),
        said: "Groq: ligada. Clique em “Usar esta” para ela responder.".into(),
        relay: true,
        ..minds(vec![
            plan,
            member(
                "codex",
                "ChatGPT",
                "seu plano",
                "O Codex está aqui. Falta entrar na sua conta.",
                MemberState::NeedsLogin,
            ),
            member("gemini", "Gemini", "chave", "Hoje: 12 pedidos, 84 mil tokens.", MemberState::Ready),
            member("groq", "Groq", "chave", "Sem uso hoje.", MemberState::Ready),
        ])
    });
    studio.picture(&folder.join("22-ias.png"))?;
    // The wheel, over a box to write in and over a card.
    for y in [430.0, 230.0] {
        let position = LogicalPosition::new(300.0, y);
        studio.screen.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: -160.0 });
        studio.wait(300);
    }
    studio.picture(&folder.join("22-ias-rolada.png"))?;
    ui.set_in_settings(false);
    studio.wait(100);
    ui.set_in_settings(true);
    studio.picture(&folder.join("22-ias-reaberta.png"))?;

    ui.set_settings_tab(1);
    ui.set_pet(PetView { on_top: true, size: 1, sleeps: 1, talks: true, can_start: true, ..PetView::default() });
    studio.picture(&folder.join("23-aparencia.png"))?;
    ui.set_settings(SettingsView {
        problem: "Ctrl+Shift+Space já é o atalho de outro programa. Escolha outro.".into(),
        ..settings("tokyo-midnight")
    });
    studio.picture(&folder.join("23-aparencia-atalho.png"))?;
    ui.set_settings(settings("tokyo-midnight"));

    ui.set_settings_tab(2);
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
            model("Mais preciso", "1,4 GB, até 1,8 GB de memória enquanto usa", false, true),
        ])),
        languages: ModelRc::new(VecModel::from_iter(
            ["Português", "English", "Español", "Automático"].map(SharedString::from),
        )),
        ask_at_once: true,
        wake: WakeView {
            can: true,
            note:
                "Para chamar sem usar as mãos. O microfone fica aberto enquanto isto estiver ligado; nada do que ele \
                   ouve é guardado nem sai do computador."
                    .into(),
            ..WakeView::default()
        },
        ..VoiceView::default()
    });
    studio.picture(&folder.join("15-ajustes-voz.png"))?;
    let voice = ui.get_voice();
    let wake = |on, line: &str, note: &str| WakeView {
        known: true,
        called: "Navi".into(),
        on,
        can: true,
        line: line.into(),
        step: if line.is_empty() { SharedString::new() } else { "3 de 4".into() },
        note: note.into(),
    };
    let teaching = wake(false, "Navi, que horas são?", "Foi curto demais. Fale de novo.");
    ui.set_level(0.7);
    ui.set_voice(VoiceView { wake: teaching, ..voice.clone() });
    studio.picture(&folder.join("15-ei-navi-gravando.png"))?;
    let open = "O microfone está aberto. O Navi só compara o som com a sua gravação, aqui no computador, e joga fora. \
                Com fone Bluetooth, a música pode perder qualidade.";
    ui.set_voice(VoiceView { wake: wake(true, "", open), ..voice.clone() });
    studio.picture(&folder.join("15-ei-navi-ligado.png"))?;
    ui.set_voice(voice);

    ui.set_guard(GuardView {
        can: true,
        on: true,
        firefox: false,
        quiet: ModelRc::new(VecModel::from_iter(["lojadobairro.shop".into(), "AnyDesk".into()])),
    });
    ui.set_settings_tab(3);
    let server = |name: &str, summary: &str, state, note: &str| ServerView {
        name: name.into(),
        summary: summary.into(),
        state,
        note: note.into(),
    };
    ui.set_tools(ToolsView {
        trust: 1,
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
    studio.click(540.0, 183.0);
    studio.picture(&folder.join("16-sem-perguntas.png"))?;
    for _ in 0..7 {
        let (position, delta_x, delta_y) = (LogicalPosition::new(340.0, 400.0), 0.0, -60.0);
        studio.screen.dispatch_event(WindowEvent::PointerScrolled { position, delta_x, delta_y });
        studio.wait(20);
    }
    studio.picture(&folder.join("16-guarda.png"))?;

    ui.set_settings_tab(4);
    let fact = |id, text: &str| FactView { id, text: text.into() };
    let place = |name: &str, notes: &str| PlaceView { name: name.into(), notes: notes.into() };
    let lesson = |id, text: &str, about: &str| LessonView { id, text: text.into(), about: about.into() };
    ui.set_memory(MemoryView {
        base: true,
        base_note: "17 regras de como fazer bem feito, e como mexer em 25 apps e sites. O que você corrigir vence."
            .into(),
        lessons: ModelRc::new(VecModel::from(vec![
            lesson(1, "Planilhas sempre com o total na última linha", ""),
            lesson(2, "Usar aspas simples", "loja-da-bia"),
        ])),
        words: ModelRc::new(VecModel::from(vec![WordView { heard: "tracer".into(), meant: "Traycer".into() }])),
        places: ModelRc::new(VecModel::from(vec![
            place("SistemaLoja", "Cadastro: menu Clientes > Novo. Campos Nome, Telefone. Salvar volta para a lista."),
            place("mercadolivre.com.br", "Buscar no topo; filtro de preço à esquerda."),
        ])),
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

    ui.set_settings_tab(5);
    let routine = |name: &str, does: &str| RoutineView { name: name.into(), does: does.into() };
    ui.set_routines(RoutinesView {
        routines: ModelRc::new(VecModel::from(vec![
            routine("começar o dia", "Roda sozinha: seg a sex 08:30. Abre https://mail.google.com, Spotify. Pergunta “quais as notícias de hoje?”."),
            routine("cadastrar clientes", "Repete 4 passos para 20 itens."),
            routine("modo foco", "Abre https://www.youtube.com/results?search_query=lo-fi."),
        ])),
        problem: "".into(),
    });
    studio.picture(&folder.join("18-ajustes-rotinas.png"))?;

    ui.set_settings_tab(-1);
    let (mut minds, mut voice) = (ui.get_minds(), ui.get_voice());
    (minds.who, minds.who_note) = ("Gemini".into(), "Hoje: 3 pedidos, 4,1 mil tokens.".into());
    voice.wake.called = "Navi".into();
    ui.set_minds(minds);
    ui.set_voice(voice);
    studio.picture(&folder.join("08-ajustes-simples.png"))?;
    ui.set_settings_tab(6);
    studio.picture(&folder.join("65-ajustes-acessibilidade.png"))?;
    let voices = ["Automática, pela língua do texto", "Zira, inglês"].map(SharedString::from);
    ui.set_access(AccessView {
        no_voice: true,
        voices: ModelRc::new(VecModel::from_iter(voices)),
        problem: "Win+Alt+L já é o atalho de outro programa. Escolha outro nos ajustes.".into(),
        shows: true,
        tone: 2,
        ..access()
    });
    studio.picture(&folder.join("65-acessibilidade-sem-voz.png"))?;
    for _ in 0..30 {
        let (position, delta_x, delta_y) = (LogicalPosition::new(340.0, 400.0), 0.0, -60.0);
        studio.screen.dispatch_event(WindowEvent::PointerScrolled { position, delta_x, delta_y });
        studio.wait(20);
    }
    studio.picture(&folder.join("65-acessibilidade-fim.png"))?;
    ui.set_look(view::high_contrast());
    ui.set_access(AccessView { contrast: true, ..access() });
    studio.picture(&folder.join("65-alto-contraste.png"))?;
    ui.set_look(view::look(Rice::find("tokyo-midnight")));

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
    ui.set_in_history(false);
    lessons(ui, &studio, folder)
}
