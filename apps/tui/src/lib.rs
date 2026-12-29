use anyhow::Result;
use crossterm::{
    event::{Event, KeyCode, read},
    execute,
    terminal::*,
};
use ratatui::{Terminal, backend::CrosstermBackend, widgets::Paragraph};
use sophy_model::*;
struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            std::io::stdout(),
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
    }
}
pub fn run(mut r: Request, save: Option<&str>) -> Result<()> {
    enable_raw_mode()?;
    let _guard = Screen;
    execute!(std::io::stdout(), EnterAlternateScreen)?;
    let mut t = Terminal::new(CrosstermBackend::new(std::io::stdout()))?;
    let mut body = String::new();
    loop {
        t.draw(|f|f.render_widget(Paragraph::new(format!("Sophy  {}  {}  {:?}\nc compat   b burn-in   Enter compute   e export   q quit\n{}",r.action,r.compat,r.burn(1),body)),f.area()))?;
        if let Event::Key(k) = read()? {
            match k.code {
                KeyCode::Char('q') => return Ok(()),
                KeyCode::Char('c') => {
                    r.compat = match r.compat {
                        Compat::Sophy => Compat::Beastx,
                        Compat::Beastx => Compat::Beast2,
                        Compat::Beast2 => Compat::Tracer,
                        _ => Compat::Sophy,
                    }
                }
                KeyCode::Char('b') => {
                    r.burnin = Some(Burnin::Percent(if r.burn(1) == Burnin::Percent(0) {
                        10
                    } else {
                        0
                    }))
                }
                KeyCode::Enter => {
                    let mut data = vec![];
                    body = match sophy_service::run(&r, &Context::default(), &mut data) {
                        Ok(()) => String::from_utf8_lossy(&data).into_owned(),
                        Err(e) => e.to_string(),
                    }
                }
                KeyCode::Char('e') => {
                    let p = save.unwrap_or("sophy.json");
                    body = match atomic(p.as_ref(), |w| Ok(serde_json::to_writer_pretty(w, &r)?)) {
                        Ok(()) => format!("sophy {} --config {p}", r.action),
                        Err(e) => e.to_string(),
                    };
                }
                _ => {}
            }
        }
    }
}
