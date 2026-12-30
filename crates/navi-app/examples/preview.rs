//! Draws the window without a screen, in the states that matter, into pictures:
//! `cargo run -p navi-app --example preview -- <folder>`. The colors, texts and sizes are the real ones;
//! round corners and the shadow are Windows' own and do not show here.

use std::cell::RefCell;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use navi_app::ui::{AppWindow, Exchange, Phase, Remedy, SettingsView};
use navi_app::view;
use navi_core::theme::Rice;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalSize, ModelRc, PhysicalSize, PlatformError, Rgb8Pixel, SharedString, VecModel};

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

    fn draw(&self) -> Vec<Rgb8Pixel> {
        let size = self.screen.size();
        let mut pixels = vec![Rgb8Pixel::default(); (size.width * size.height) as usize];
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
        let mut encoder = png::Encoder::new(std::fs::File::create(file)?, size.width, size.height);
        encoder.set_color(png::ColorType::Rgb);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        encoder.write_header()?.write_image_data(&bytes)?;
        println!("{} {}x{}", file.display(), size.width, size.height);
        Ok(())
    }
}

fn exchange(question: &str, answer: &str) -> Exchange {
    let blocks = Rc::new(VecModel::default());
    view::show_answer(answer, &blocks);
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
        model: "claude-sonnet-5-6".into(),
        models: ModelRc::new(VecModel::from_iter([SharedString::from("claude-sonnet-5-6")])),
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
    studio.picture(&folder.join("01-sem-chave.png"))?;
    ui.set_ready(true);
    studio.picture(&folder.join("02-parado.png"))?;
    ui.set_question(
        "Como acho os maiores arquivos da pasta Downloads? Quero ver os dez primeiros, do maior para o menor".into(),
    );
    studio.picture(&folder.join("03-escrevendo.png"))?;
    ui.set_question("".into());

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
    Ok(())
}
