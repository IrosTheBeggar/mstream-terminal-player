//! Drive the TUI from a script, so a whole flow can be walked without a human
//! at the keyboard.
//!
//! Keys go through exactly the path a real key press takes —
//! `map_key(key, app.input_mode())` then `App::handle_action` then
//! `ui::render` — so this exercises the real state machine and the real
//! drawing code, not a parallel imitation of them. Anything it proves, the
//! app does.
//!
//! Two modes:
//!   * **offline** (default) — no server, no threads. Worker replies are
//!     supplied by `@event` steps, so a run is deterministic and belongs in
//!     CI.
//!   * **`--live`** — spawns the real audio and API workers and talks to a
//!     real server, so genuine replies (and genuine surprises) come back.

use std::time::{Duration, Instant};

use clap::Args;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Rect;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::api::types::Ping;
use crate::discovery::DiscoveredServer;
use crate::tui::app::{App, Effect};
use crate::tui::ui;
use crate::tui::worker::{self, Event};

#[derive(Args)]
pub struct ReplayArgs {
    /// Comma-separated steps. Keys by name (Down, Enter, Esc, Tab,
    /// Backspace, Space, PageDown, ctrl+c), single characters (q, a, 2),
    /// quoted text to type ('hunter2'), `@event` to inject a worker reply,
    /// `wait:500` to pause, `click:20x22` and `move:20x22` for the pointer,
    /// `frame` to print the screen, and `html` to print it with its colours
    /// as a self-contained page.
    pub script: String,

    /// Talk to a real server with real workers instead of injected replies.
    #[arg(long)]
    pub live: bool,

    /// Save settings and the browse path on the way out, the way the real
    /// binary does. Off by default: a script that turns the volume down to
    /// listen to nothing, or walks into some folder to have something to
    /// walk out of, should not leave the player that way afterwards.
    #[arg(long)]
    pub remember: bool,

    /// Print the screen after every step, not just at the end.
    #[arg(long)]
    pub frames: bool,

    #[arg(long, default_value_t = 100)]
    pub width: u16,

    #[arg(long, default_value_t = 32)]
    pub height: u16,

    /// How long to wait for worker replies after each step, in live mode.
    #[arg(long, default_value_t = 400)]
    pub wait_ms: u64,

    #[command(flatten)]
    pub conn: crate::cmd_library::ConnArgs,
}

enum Step {
    Key(KeyEvent),
    /// A pointer event at a screen position.
    Mouse(MouseEvent),
    Inject(Event),
    Wait(Duration),
    Frame,
    /// A frame that keeps its colours: the buffer as a self-contained HTML
    /// page. `frame` flattens every style away, which is right for asserting
    /// on text and useless for showing anyone what the player looks like.
    Html,
}

fn key(code: KeyCode) -> Step {
    Step::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

/// Sample servers for `@servers`, shaped like a real advert: one that can be
/// paired with, one that can't.
fn sample_servers() -> Vec<DiscoveredServer> {
    vec![
        DiscoveredServer {
            name: "Living Room".into(),
            base_url: "http://192.168.1.71:3999".into(),
            version: Some("6.19.2".into()),
            quick_connect: true,
        },
        DiscoveredServer {
            name: "Attic".into(),
            base_url: "http://192.168.1.9:3000".into(),
            version: None,
            quick_connect: false,
        },
    ]
}

fn parse_step(raw: &str, app_server: &str) -> Result<Step, String> {
    let token = raw.trim();
    if token.is_empty() {
        return Err("empty step".to_string());
    }

    // 'quoted text' types each character.
    if let Some(text) = token
        .strip_prefix('\'')
        .and_then(|t| t.strip_suffix('\''))
        .or_else(|| token.strip_prefix('"').and_then(|t| t.strip_suffix('"')))
    {
        return Ok(Step::Key(KeyEvent::new(
            KeyCode::Char(text.chars().next().unwrap_or(' ')),
            KeyModifiers::NONE,
        )));
    }

    // `click:20x22` presses the left button there; `move:20x22` only moves
    // the pointer over it, which is what the progress bar lights up for.
    // Crossed rather than comma'd because the script itself is comma-separated
    // — a position written with a comma in it arrives as two steps.
    for (prefix, kind) in
        [("click:", MouseEventKind::Down(MouseButton::Left)), ("move:", MouseEventKind::Moved)]
    {
        let Some(at) = token.strip_prefix(prefix) else { continue };
        let (x, y) = at
            .split_once(['x', 'X'])
            .ok_or_else(|| format!("bad position '{token}' — write it as click:20x22"))?;
        let column: u16 = x.trim().parse().map_err(|_| format!("bad column in '{token}'"))?;
        let row: u16 = y.trim().parse().map_err(|_| format!("bad row in '{token}'"))?;
        return Ok(Step::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }

    if let Some(ms) = token.strip_prefix("wait:") {
        let ms: u64 = ms.parse().map_err(|_| format!("bad wait '{token}'"))?;
        return Ok(Step::Wait(Duration::from_millis(ms)));
    }

    if let Some(name) = token.strip_prefix('@') {
        let (name, arg) = match name.split_once(':') {
            Some((name, arg)) => (name, Some(arg.to_string())),
            None => (name, None),
        };
        let event = match name {
            "servers" => Event::ServersDiscovered(sample_servers()),
            "no-servers" => Event::ServersDiscovered(Vec::new()),
            "needs-login" => {
                let server = arg.unwrap_or_else(|| app_server.to_string());
                Event::NeedsLogin { id: server.clone(), server, token: None }
            }
            "connected" => {
                let server = arg.unwrap_or_else(|| app_server.to_string());
                Event::Connected {
                    id: server.clone(),
                    server,
                    username: Some("tester".into()),
                    token: Some("token".into()),
                    ping: Box::new(Ping { vpaths: vec!["testlib".into()], ..Default::default() }),
                }
            }
            // To the token `@connected` signed in with.
            "unauthorized" => Event::Unauthorized { token: Some("token".into()) },
            // The tunnel under the scripted identity is up at `arg` (or the
            // default port); a session waiting on it connects through it.
            "tunnel" => Event::TunnelUp {
                id: format!("{}{}", crate::quickconnect::TUNNEL_ID_PREFIX, "replaytestendpoint"),
                local_url: arg.unwrap_or_else(|| "http://127.0.0.1:7000".to_string()),
                local_token: String::new(),
            },
            "error" => Event::Error(arg.unwrap_or_else(|| "something went wrong".into())),
            other => return Err(format!("unknown event '@{other}'")),
        };
        return Ok(Step::Inject(event));
    }

    if token.eq_ignore_ascii_case("frame") {
        return Ok(Step::Frame);
    }

    if token.eq_ignore_ascii_case("html") {
        return Ok(Step::Html);
    }

    if let Some(rest) = token.strip_prefix("ctrl+") {
        let c = rest.chars().next().ok_or_else(|| format!("bad key '{token}'"))?;
        return Ok(Step::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)));
    }

    let step = match token.to_ascii_lowercase().as_str() {
        "up" => key(KeyCode::Up),
        "down" => key(KeyCode::Down),
        "left" => key(KeyCode::Left),
        "right" => key(KeyCode::Right),
        "enter" => key(KeyCode::Enter),
        "esc" => key(KeyCode::Esc),
        "tab" => key(KeyCode::Tab),
        "backspace" => key(KeyCode::Backspace),
        "space" => key(KeyCode::Char(' ')),
        "home" => key(KeyCode::Home),
        "end" => key(KeyCode::End),
        "pageup" => key(KeyCode::PageUp),
        "pagedown" => key(KeyCode::PageDown),
        _ => {
            let mut chars = token.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => key(KeyCode::Char(c)),
                _ => return Err(format!("unknown step '{token}'")),
            }
        }
    };
    Ok(step)
}

/// Split a script on commas, keeping quoted runs intact.
fn split_script(script: &str) -> Vec<String> {
    let mut steps = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for c in script.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => {
                quote = None;
                current.push(c);
            }
            (Some(_), c) => current.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                current.push(c);
            }
            (None, ',') => {
                steps.push(std::mem::take(&mut current));
            }
            (None, c) => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        steps.push(current);
    }
    steps.into_iter().filter(|s| !s.trim().is_empty()).collect()
}

/// Expand quoted text into one key step per character.
fn expand(raw: &str, app_server: &str) -> Result<Vec<Step>, String> {
    let token = raw.trim();
    let quoted = token
        .strip_prefix('\'')
        .and_then(|t| t.strip_suffix('\''))
        .or_else(|| token.strip_prefix('"').and_then(|t| t.strip_suffix('"')));
    match quoted {
        Some(text) => Ok(text
            .chars()
            .map(|c| Step::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)))
            .collect()),
        None => Ok(vec![parse_step(token, app_server)?]),
    }
}

/// The sixteen system colours as Windows Terminal's Campbell scheme paints
/// them — the palette this player is developed against, so an exported frame
/// looks like the terminal it came from rather than 1990s VGA.
const CAMPBELL: [(u8, u8, u8); 16] = [
    (0x0C, 0x0C, 0x0C),
    (0xC5, 0x0F, 0x1F),
    (0x13, 0xA1, 0x0E),
    (0xC1, 0x9C, 0x00),
    (0x00, 0x37, 0xDA),
    (0x88, 0x17, 0x98),
    (0x3A, 0x96, 0xDD),
    (0xCC, 0xCC, 0xCC),
    (0x76, 0x76, 0x76),
    (0xE7, 0x48, 0x56),
    (0x16, 0xC6, 0x0C),
    (0xF9, 0xF1, 0xA5),
    (0x3B, 0x78, 0xFF),
    (0xB4, 0x00, 0x9E),
    (0x61, 0xD6, 0xD6),
    (0xF2, 0xF2, 0xF2),
];

/// An xterm-256 index as RGB: the system sixteen, the 6×6×6 cube, then the
/// grayscale ramp.
fn xterm(index: u8) -> (u8, u8, u8) {
    match index {
        0..=15 => CAMPBELL[index as usize],
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { v * 40 + 55 };
            (level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        _ => {
            let g = (index - 232) * 10 + 8;
            (g, g, g)
        }
    }
}

/// A ratatui colour as `#rrggbb`, or `None` for the terminal default.
fn css(colour: ratatui::style::Color) -> Option<String> {
    use ratatui::style::Color;
    let (r, g, b) = match colour {
        Color::Reset => return None,
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Indexed(i) => xterm(i),
        Color::Black => CAMPBELL[0],
        Color::Red => CAMPBELL[1],
        Color::Green => CAMPBELL[2],
        Color::Yellow => CAMPBELL[3],
        Color::Blue => CAMPBELL[4],
        Color::Magenta => CAMPBELL[5],
        Color::Cyan => CAMPBELL[6],
        Color::Gray => CAMPBELL[7],
        Color::DarkGray => CAMPBELL[8],
        Color::LightRed => CAMPBELL[9],
        Color::LightGreen => CAMPBELL[10],
        Color::LightYellow => CAMPBELL[11],
        Color::LightBlue => CAMPBELL[12],
        Color::LightMagenta => CAMPBELL[13],
        Color::LightCyan => CAMPBELL[14],
        Color::White => CAMPBELL[15],
    };
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// The screen with its colours, as one self-contained page. Runs of cells
/// sharing a style become one span, the way the canvas merges its lines, so
/// a mostly-plain frame is mostly plain text.
fn buffer_html(terminal: &Terminal<TestBackend>) -> String {
    use ratatui::style::Modifier;

    let buffer = terminal.backend().buffer();
    let mut rows = String::new();
    for y in 0..buffer.area.height {
        let mut run: Option<(String, String)> = None; // (style attr, text)
        for x in 0..buffer.area.width {
            let cell = &buffer[(x, y)];
            let reversed = cell.modifier.contains(Modifier::REVERSED);
            let (fg, bg) = if reversed { (cell.bg, cell.fg) } else { (cell.fg, cell.bg) };
            let mut style = String::new();
            if let Some(colour) = css(fg) {
                style.push_str(&format!("color:{colour};"));
            }
            if let Some(colour) = css(bg) {
                style.push_str(&format!("background:{colour};"));
            } else if reversed {
                // Reversed over the default background: paint the default
                // foreground behind it, or the swap is invisible.
                style.push_str("background:#cccccc;");
            }
            if cell.modifier.contains(Modifier::BOLD) {
                style.push_str("font-weight:700;");
            }
            if cell.modifier.contains(Modifier::ITALIC) {
                style.push_str("font-style:italic;");
            }
            if cell.modifier.contains(Modifier::UNDERLINED) {
                style.push_str("text-decoration:underline;");
            }
            if cell.modifier.contains(Modifier::DIM) {
                style.push_str("opacity:.6;");
            }
            let glyph: String = cell
                .symbol()
                .chars()
                .map(|c| match c {
                    '&' => "&amp;".to_string(),
                    '<' => "&lt;".to_string(),
                    '>' => "&gt;".to_string(),
                    c => c.to_string(),
                })
                .collect();
            match &mut run {
                Some((current, text)) if *current == style => text.push_str(&glyph),
                _ => {
                    if let Some((style, text)) = run.take() {
                        rows.push_str(&span(&style, &text));
                    }
                    run = Some((style, glyph));
                }
            }
        }
        if let Some((style, text)) = run.take() {
            rows.push_str(&span(&style, &text));
        }
        rows.push('\n');
    }

    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<style>\n\
         body {{ background:#0c0c0c; margin:0; padding:24px; display:table }}\n\
         pre {{ margin:0; color:#cccccc; font:14px/1.3 'Cascadia Mono', Consolas, \
         'DejaVu Sans Mono', monospace }}\n\
         </style>\n<pre>{}</pre>",
        rows.trim_end()
    )
}

fn span(style: &str, text: &str) -> String {
    if style.is_empty() {
        text.to_string()
    } else {
        format!("<span style=\"{style}\">{text}</span>")
    }
}

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    let mut out = String::new();
    for y in 0..buffer.area.height {
        let mut row = String::new();
        for x in 0..buffer.area.width {
            row.push_str(buffer[(x, y)].symbol());
        }
        out.push_str(row.trim_end());
        out.push('\n');
    }
    // Collapse the blank padding a centred splash leaves behind.
    out.trim_matches('\n').to_string() + "\n"
}

pub fn run(args: ReplayArgs) -> i32 {
    let mut terminal = match Terminal::new(TestBackend::new(args.width, args.height)) {
        Ok(terminal) => terminal,
        Err(e) => {
            eprintln!("error: could not create a test terminal: {e}");
            return 1;
        }
    };

    // Live mode starts from the same place the real binary would — same
    // stored server, token, browse path and preferences.
    let mut app = if args.live {
        let start =
            crate::tui::startup(args.conn.server.clone(), args.conn.token.clone(), None);
        // Same palette the real binary would draw with, so a replay is a
        // faithful picture of what someone's config actually produces.
        ui::set_theme(crate::tui::theme_for(&start.theme));
        ui::set_glyphs(crate::tui::glyphs_for(&start.display));
        ui::set_sizing(ui::Sizing::from_prefs(&start.display));
        crate::tui::app_from(start)
    } else {
        App::new(None, None, None)
    };
    let mut pending = if args.live { app.start() } else { Vec::new() };

    let live = args.live.then(|| {
        let (event_tx, event_rx) = std::sync::mpsc::channel();
        let (audio_tx, tap) = worker::spawn_audio(event_tx.clone());
        let api_tx = worker::spawn_api(event_tx.clone());
        app.tap = Some(tap);
        (event_tx, event_rx, audio_tx, api_tx)
    });

    let raw_steps = split_script(&args.script);
    let mut steps: Vec<(String, Step)> = Vec::new();
    for raw in &raw_steps {
        match expand(raw, &app.connect.server) {
            Ok(expanded) => {
                for step in expanded {
                    steps.push((raw.trim().to_string(), step));
                }
            }
            Err(e) => {
                eprintln!("error: {e}");
                return 2;
            }
        }
    }

    let settle = |app: &mut App, pending: &mut Vec<Effect>| {
        let Some((event_tx, event_rx, audio_tx, api_tx)) = live.as_ref() else {
            return;
        };
        // Wait only when a worker owes us an answer, and wait for *every*
        // outstanding one. Counting matters: a discovery browse and a tunnel
        // dial can be in flight together, and stopping at the first reply
        // would let later steps run while the second is still connecting.
        let mut outstanding = 0usize;
        let mut deadline = Instant::now();
        loop {
            let asked = pending
                .iter()
                .filter(|effect| matches!(effect, Effect::Api(_) | Effect::Discover))
                .count();
            if asked > 0 {
                outstanding += asked;
                deadline = Instant::now() + Duration::from_millis(args.wait_ms);
            }
            crate::tui::dispatch(app, pending, audio_tx, api_tx, event_tx);

            let event = if outstanding > 0 {
                deadline
                    .checked_duration_since(Instant::now())
                    .and_then(|remaining| event_rx.recv_timeout(remaining).ok())
            } else {
                event_rx.try_recv().ok()
            };
            let Some(event) = event else { break };

            // Status ticks arrive every hundred milliseconds and say nothing
            // about a flow, so they are neither reported nor counted as an
            // answer.
            if !matches!(event, Event::Status(_)) {
                outstanding = outstanding.saturating_sub(1);
                println!("   ← {}", redact(&format!("{event:?}")));
            }
            let more = app.apply_event(event);
            pending.extend(more);
        }
    };

    let mut just_printed = false;
    for (index, (label, step)) in steps.iter().enumerate() {
        match step {
            Step::Key(key) => {
                println!("── {}. {label}", index + 1);
                match app.keymap.action(*key, app.input_mode()) {
                    Some(action) => {
                        let effects = app.handle_action(action.clone());
                        report(&effects);
                        pending.extend(effects);
                    }
                    None => println!("   (key ignored in this mode)"),
                }
            }
            Step::Inject(_) => {
                println!("── {}. {label}", index + 1);
                // Rebuilt so `@needs-login` picks up the server as it is now.
                let event = match parse_step(label, &app.connect.server) {
                    Ok(Step::Inject(event)) => event,
                    _ => unreachable!("re-parsed an injected event"),
                };
                let effects = app.apply_event(event);
                report(&effects);
                pending.extend(effects);
            }
            Step::Mouse(mouse) => {
                println!("── {}. {label}", index + 1);
                let area = Rect { x: 0, y: 0, width: args.width, height: args.height };
                let effects = crate::tui::on_mouse(&mut app, *mouse, area);
                report(&effects);
                pending.extend(effects);
            }
            Step::Wait(duration) => {
                println!("── {}. {label}", index + 1);
                // Drawn through, at the rate the real loop draws at, rather
                // than slept through and drawn once at the end.
                //
                // Anything that moves on a timer — the visualiser's
                // smoothing, a meter's ballistics — advances per frame from
                // the time since the last one. Sleeping through a wait gave
                // it a single frame carrying the whole gap, which its own
                // clamp then cut back to a quarter of a second. A VU meter
                // that had had two and a half seconds of silence looked
                // barely moved, and the harness was the only thing wrong.
                let until = Instant::now() + *duration;
                loop {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    std::thread::sleep(crate::tui::poll_interval(&app).min(left));
                    settle(&mut app, &mut pending);
                    if let Err(e) = terminal.draw(|frame| ui::render(frame, &mut app)) {
                        eprintln!("error: render failed: {e}");
                        return 1;
                    }
                }
            }
            Step::Frame | Step::Html => {}
        }

        settle(&mut app, &mut pending);

        if let Err(e) = terminal.draw(|frame| ui::render(frame, &mut app)) {
            eprintln!("error: render failed: {e}");
            return 1;
        }
        just_printed = args.frames || matches!(step, Step::Frame | Step::Html);
        if matches!(step, Step::Html) {
            println!("{}", buffer_html(&terminal));
        } else if just_printed {
            println!("{}", buffer_text(&terminal));
        }
        if app.should_quit {
            println!("(app quit)");
            break;
        }
    }

    // The closing screen, unless the script already asked for it as its last
    // step. The same buffer twice reads as two samples that did not change,
    // which is exactly how a perfectly healthy player looks stalled — it cost
    // an afternoon chasing a seek bug that was never there.
    if !just_printed {
        println!("{}", buffer_text(&terminal));
    }
    // Only when asked. This mirrors what the real binary does on the way out,
    // which is worth being able to exercise — but it writes the volume and
    // the browse path into the settings the player really starts from, and a
    // script is a poor author of those. Left on by default it quietly turned
    // the volume to nothing and moved the file browser three folders deep,
    // and the player had to be asked why it started that way.
    if args.live && args.remember {
        crate::tui::remember(&app);
    }
    0
}

fn report(effects: &[Effect]) {
    for effect in effects {
        println!("   → {}", redact(&format!("{effect:?}")));
    }
}

/// Secrets never reach the transcript: a token, a password, a pairing code
/// or a loopback token inside a Debug print is replaced by a marker. The
/// harness prints every event and effect, and a `Connected` or a `Login`
/// carries the session's (the review's finding) — a transcript pasted into
/// a bug report must not carry a working credential with it.
fn redact(text: &str) -> String {
    static SECRET: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = SECRET.get_or_init(|| {
        regex::Regex::new(
            r#"(?P<key>\b(?:token|password|credential|local_token|code|guest_token|ticket)\b: (?:Some\()?)"[^"]*""#,
        )
        .expect("a fixed pattern")
    });
    re.replace_all(text, r#"${key}"<redacted>""#).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_scripts_keeping_quoted_text_together() {
        let steps = split_script("Down, Enter, 'a,b', q");
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[2].trim(), "'a,b'");
    }

    #[test]
    fn expands_quoted_text_into_one_key_per_character() {
        let steps = expand("'abc'", "").unwrap();
        assert_eq!(steps.len(), 3);
    }

    #[test]
    fn parses_the_key_vocabulary() {
        for name in ["Down", "enter", "Esc", "Tab", "PageDown", "space", "q", "2"] {
            assert!(parse_step(name, "").is_ok(), "failed on {name}");
        }
        assert!(matches!(parse_step("ctrl+c", ""), Ok(Step::Key(k)) if k.modifiers == KeyModifiers::CONTROL));
        assert!(matches!(parse_step("html", ""), Ok(Step::Html)));
        assert!(parse_step("nonsense", "").is_err());
        assert!(parse_step("@nope", "").is_err());
    }

    #[test]
    fn an_html_frame_keeps_its_colours_and_escapes_its_text() {
        let mut terminal = Terminal::new(TestBackend::new(12, 1)).unwrap();
        terminal
            .draw(|frame| {
                let line = ratatui::text::Line::from(vec![
                    ratatui::text::Span::styled(
                        "a<b",
                        ratatui::style::Style::new()
                            .fg(ratatui::style::Color::Rgb(1, 2, 3))
                            .bg(ratatui::style::Color::Indexed(196)),
                    ),
                    ratatui::text::Span::raw("plain"),
                ]);
                frame.render_widget(ratatui::widgets::Paragraph::new(line), frame.area());
            })
            .unwrap();

        let html = buffer_html(&terminal);
        assert!(html.starts_with("<!doctype html>"));
        // Rgb passes through; 196 is the cube's full red.
        assert!(html.contains("color:#010203;background:#ff0000;"), "{html}");
        assert!(html.contains("a&lt;b"), "a symbol is data, not markup");
        assert!(html.contains("plain"));
    }

    #[test]
    fn secrets_are_redacted_from_the_transcript() {
        let event = Event::Connected {
            server: "http://h".into(),
            id: "http://h".into(),
            username: Some("tester".into()),
            token: Some("s3cret".into()),
            ping: Box::default(),
        };
        let shown = redact(&format!("{event:?}"));
        assert!(!shown.contains("s3cret") && shown.contains("token: Some(\"<redacted>\")"), "{shown}");
        assert!(shown.contains("tester"), "only the secrets go: {shown}");
        let cmd = crate::tui::worker::ApiCmd::Login {
            server: "s".into(),
            identity: "s".into(),
            username: "u".into(),
            password: "pw".into(),
            self_signed: false,
            local_token: Some("lt".into()),
            peer: None,
        };
        let shown = redact(&format!("{cmd:?}"));
        assert!(!shown.contains("\"pw\"") && !shown.contains("\"lt\""), "{shown}");
    }

    #[test]
    fn needs_login_defaults_to_the_server_in_hand() {
        let step = parse_step("@needs-login", "http://host:3999").unwrap();
        match step {
            Step::Inject(Event::NeedsLogin { server, .. }) => {
                assert_eq!(server, "http://host:3999");
            }
            _ => panic!("expected a NeedsLogin injection"),
        }
    }
}
