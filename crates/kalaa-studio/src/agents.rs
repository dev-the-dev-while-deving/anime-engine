//! The Agents tab: talk to Claude Code or Codex running on this PC. Each message runs the agent's own
//! command line headless in the project folder, with Kalaa's MCP server (`kalaa mcp`) attached, so it can
//! read and edit clips, render frames to look at and put work up at a pipeline gate. Its edits land in the
//! project's files, and the Studio reloads them as they come in. Antigravity has no headless mode: it
//! connects to the same MCP server from its own window.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

use egui::{RichText, Ui};
use serde_json::{json, Value};

use crate::app::Studio;
use crate::pipeline::STAGES;
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Agent {
    Claude,
    Codex,
    Antigravity,
}

impl Agent {
    pub const ALL: [Agent; 3] = [Agent::Claude, Agent::Codex, Agent::Antigravity];

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
            Agent::Antigravity => "Antigravity",
        }
    }

    /// Who leads which stages by default (story and review, shots and animation, visuals).
    pub fn default_for(stage: usize) -> Agent {
        match stage {
            0..=3 | 10 | 11 => Agent::Claude,
            4 | 5 | 8 | 9 => Agent::Antigravity,
            _ => Agent::Codex,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    You,
    Said,
    Tool,
    Note,
    Error,
}

pub struct Msg {
    pub who: String,
    pub kind: Kind,
    pub text: String,
}

enum Event {
    Session(String),
    Text(String),
    Tool(String),
    Error(String),
    Done(Option<String>),
}

struct Run {
    agent: Agent,
    child: Arc<Mutex<Child>>,
    rx: Receiver<Event>,
}

pub struct Agents {
    pub agent: Agent,
    pub input: String,
    pub log: Vec<Msg>,
    run: Option<Run>,
    claude_session: Option<String>,
    codex_session: Option<String>,
    pub claude_cmd: String,
    pub codex_cmd: String,
    pub codex_args: String,
    pub show_setup: bool,
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            agent: Agent::Claude,
            input: String::new(),
            log: Vec::new(),
            run: None,
            claude_session: None,
            codex_session: None,
            claude_cmd: "claude".into(),
            codex_cmd: "codex".into(),
            codex_args: "--full-auto --skip-git-repo-check".into(),
            show_setup: false,
        }
    }
}

impl Agents {
    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    /// Take what the running agent said since the last frame. True when it finished.
    pub fn poll(&mut self) -> bool {
        let Some(run) = &self.run else { return false };
        let who = run.agent.name().to_string();
        let mut finished = false;
        while let Ok(e) = run.rx.try_recv() {
            match e {
                Event::Session(id) => match run.agent {
                    Agent::Claude => self.claude_session = Some(id),
                    _ => self.codex_session = Some(id),
                },
                Event::Text(t) => self.log.push(Msg { who: who.clone(), kind: Kind::Said, text: t }),
                Event::Tool(t) => self.log.push(Msg { who: who.clone(), kind: Kind::Tool, text: t }),
                Event::Error(t) => self.log.push(Msg { who: who.clone(), kind: Kind::Error, text: t }),
                Event::Done(err) => {
                    if let Some(e) = err {
                        self.log.push(Msg { who: who.clone(), kind: Kind::Error, text: e });
                    }
                    finished = true;
                }
            }
        }
        if finished {
            self.run = None;
        }
        finished
    }

    fn stop(&mut self) {
        if let Some(run) = self.run.take() {
            let _ = run.child.lock().unwrap().kill();
            self.log.push(Msg {
                who: "Studio".into(),
                kind: Kind::Note,
                text: format!("Stopped {}.", run.agent.name()),
            });
        }
    }
}

/// The `kalaa` command line next to the Studio (the MCP server), or on the PATH.
fn kalaa_exe() -> PathBuf {
    let name = if cfg!(windows) { "kalaa.exe" } else { "kalaa" };
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(name)))
        .filter(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(name))
}

/// The MCP server entry every agent uses.
pub fn mcp_entry(folder: &Path) -> Value {
    json!({ "command": kalaa_exe(), "args": ["mcp", "--project", folder] })
}

/// Write `.kalaa/mcp.json` in the project for Claude Code's `--mcp-config`.
fn mcp_config(folder: &Path) -> Result<PathBuf, String> {
    let dir = folder.join(".kalaa");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("mcp.json");
    let body = json!({ "mcpServers": { "kalaa": mcp_entry(folder) } });
    std::fs::write(&path, serde_json::to_string_pretty(&body).unwrap()).map_err(|e| e.to_string())?;
    Ok(path)
}

/// What the agent is told about where it is: the project, the stage, the open clip, the playhead.
fn briefing(app: &Studio, agent: Agent) -> String {
    let stage = app.project.current();
    let (name, gate, deliverable) = STAGES[stage];
    let clip = app
        .doc
        .path
        .as_ref()
        .map(|p| p.strip_prefix(&app.project.folder).unwrap_or(p).display().to_string())
        .unwrap_or_else(|| "(unsaved: ask the director to save it first)".into());
    let selected = app.doc.selected_object.as_deref().unwrap_or("nothing");
    format!(
        "You are {} on the animated film \"{}\", working inside Kalaa Studio. Use the kalaa MCP tools for all work on \
         the film (clips, character looks, rendering, the pipeline). The production is at stage {} of 12, {name}: \
         it delivers {deliverable}, and its gate is \"{gate}\". The director has {clip} open at {:.2} s (frame {}), \
         with {selected} selected. Look at your work with render_frame before you say it is done. Keep replies short. \
         When the stage's deliverable is finished, call submit_for_review with stage {} and stop: the director \
         approves, gives notes or asks for a retake at the gate.",
        agent.name(),
        app.project.title,
        stage + 1,
        app.t,
        app.frame(),
        stage + 1
    )
}

fn send(app: &mut Studio) {
    let text = app.agents.input.trim().to_string();
    if text.is_empty() || app.agents.running() {
        return;
    }
    // The agent works on the file: save first so it sees what the director sees.
    if app.doc.dirty() && app.doc.path.is_some() {
        app.save();
    }
    let agent = app.agents.agent;
    app.agents.input.clear();
    app.agents.log.push(Msg { who: "You".into(), kind: Kind::You, text: text.clone() });
    let folder = app.project.folder.clone();
    let brief = briefing(app, agent);
    let a = &mut app.agents;
    let cmd = match agent {
        Agent::Claude => {
            let config = match mcp_config(&folder) {
                Ok(c) => c,
                Err(e) => {
                    a.log.push(Msg { who: "Studio".into(), kind: Kind::Error, text: e });
                    return;
                }
            };
            let mut c = Command::new(&a.claude_cmd);
            c.arg("-p")
                .arg(&text)
                .args(["--output-format", "stream-json", "--verbose", "--allowedTools", "mcp__kalaa"])
                .arg("--strict-mcp-config")
                .arg("--mcp-config")
                .arg(&config)
                .arg("--append-system-prompt")
                .arg(&brief);
            if let Some(s) = &a.claude_session {
                c.arg("--resume").arg(s);
            }
            c
        }
        Agent::Codex => {
            let mut c = Command::new(&a.codex_cmd);
            c.arg("exec");
            if let Some(s) = &a.codex_session {
                c.arg("resume").arg(s);
            }
            c.arg("--json");
            c.args(a.codex_args.split_whitespace());
            let entry = mcp_entry(&folder);
            c.arg("-c")
                .arg(format!("mcp_servers.kalaa.command={}", toml_str(entry["command"].as_str().unwrap_or("kalaa"))));
            c.arg("-c").arg(format!(
                "mcp_servers.kalaa.args=[\"mcp\", \"--project\", {}]",
                toml_str(&folder.display().to_string())
            ));
            c.arg(format!("{brief}\n\nThe director says: {text}"));
            c
        }
        Agent::Antigravity => {
            a.log.push(Msg {
                who: "Studio".into(),
                kind: Kind::Note,
                text: "Antigravity works from its own window: connect it to Kalaa once (Setup below), then ask it there. Its edits show up here live.".into(),
            });
            a.show_setup = true;
            return;
        }
    };
    match start(cmd, &folder, agent) {
        Ok(run) => a.run = Some(run),
        Err(e) => a.log.push(Msg {
            who: "Studio".into(),
            kind: Kind::Error,
            text: format!(
                "Could not start {}: {e}. Is it installed and signed in? Set its command under Setup.",
                agent.name()
            ),
        }),
    }
}

fn toml_str(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn start(mut cmd: Command, folder: &Path, agent: Agent) -> Result<Run, String> {
    cmd.current_dir(folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let child = Arc::new(Mutex::new(child));
    let (tx, rx) = channel();
    let err_tail = Arc::new(Mutex::new(String::new()));
    {
        let tail = err_tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap();
                t.push_str(&line);
                t.push('\n');
                if t.len() > 4000 {
                    let cut = t.len() - 4000;
                    let cut = (cut..t.len()).find(|&i| t.is_char_boundary(i)).unwrap_or(0);
                    t.drain(..cut);
                }
            }
        });
    }
    let waiter = child.clone();
    std::thread::spawn(move || {
        let mut said_anything = false;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            for e in match agent {
                Agent::Claude => claude_events(&v),
                _ => codex_events(&v),
            } {
                said_anything |= matches!(e, Event::Text(_));
                let _ = tx.send(e);
            }
        }
        let status = loop {
            if let Some(s) = waiter.lock().unwrap().try_wait().ok().flatten() {
                break Some(s);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let failed = status.is_some_and(|s| !s.success());
        let tail = err_tail.lock().unwrap().trim().to_string();
        let err = (failed || !said_anything).then(|| {
            if tail.is_empty() {
                format!("{} ended without a reply.", agent.name())
            } else {
                tail.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n")
            }
        });
        let _ = tx.send(Event::Done(err.filter(|_| failed || !said_anything)));
    });
    Ok(Run { agent, child, rx })
}

/// Claude Code's `stream-json` lines.
fn claude_events(v: &Value) -> Vec<Event> {
    let mut out = vec![];
    if let Some(id) = v.get("session_id").and_then(Value::as_str) {
        if v.get("type").and_then(Value::as_str) == Some("system") {
            out.push(Event::Session(id.to_string()));
        }
    }
    match v.get("type").and_then(Value::as_str) {
        Some("assistant") => {
            for c in v["message"]["content"].as_array().into_iter().flatten() {
                match c.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let t = c["text"].as_str().unwrap_or("").trim();
                        if !t.is_empty() {
                            out.push(Event::Text(t.to_string()));
                        }
                    }
                    Some("tool_use") => {
                        out.push(Event::Tool(tool_line(c["name"].as_str().unwrap_or("?"), &c["input"])))
                    }
                    _ => {}
                }
            }
        }
        Some("result") => {
            if let Some(id) = v.get("session_id").and_then(Value::as_str) {
                out.push(Event::Session(id.to_string()));
            }
            if v.get("is_error").and_then(Value::as_bool) == Some(true) {
                out.push(Event::Error(v["result"].as_str().unwrap_or("the agent stopped with an error").to_string()));
            }
        }
        _ => {}
    }
    out
}

/// Codex's `exec --json` lines.
fn codex_events(v: &Value) -> Vec<Event> {
    let mut out = vec![];
    let ty = v.get("type").and_then(Value::as_str).unwrap_or("");
    if let Some(id) = v.get("thread_id").or_else(|| v.get("session_id")).and_then(Value::as_str) {
        out.push(Event::Session(id.to_string()));
    }
    if ty == "item.completed" {
        let item = &v["item"];
        match item.get("type").and_then(Value::as_str).unwrap_or("") {
            "agent_message" => {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    out.push(Event::Text(t.trim().to_string()));
                }
            }
            "mcp_tool_call" => out.push(Event::Tool(tool_line(
                &format!("mcp__kalaa__{}", item["tool"].as_str().unwrap_or("?")),
                &item["arguments"],
            ))),
            "command_execution" => {
                out.push(Event::Tool(format!("ran {}", item["command"].as_str().unwrap_or("a command"))))
            }
            "error" => out.push(Event::Error(item["message"].as_str().unwrap_or("error").to_string())),
            _ => {}
        }
    } else if ty == "error" || ty == "turn.failed" {
        let m = v["message"].as_str().or_else(|| v["error"]["message"].as_str()).unwrap_or("Codex reported an error");
        out.push(Event::Error(m.to_string()));
    }
    out
}

/// One line for a tool call: `set_keys objects.ren.pose.rightUpperArm`.
fn tool_line(name: &str, input: &Value) -> String {
    let short = name.trim_start_matches("mcp__kalaa__").replace('_', " ");
    let detail = ["target", "path", "object", "summary", "clip", "command", "file_path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .unwrap_or("");
    let t = input.get("t").and_then(Value::as_f64).map(|t| format!(" at {t:.2} s")).unwrap_or_default();
    format!("{short} {detail}{t}").trim().to_string()
}

pub fn show(app: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        for a in Agent::ALL {
            let busy = app.agents.running();
            if ui.add_enabled(!busy, egui::Button::new(a.name()).selected(app.agents.agent == a)).clicked() {
                app.agents.agent = a;
            }
        }
    });
    let lead = Agent::default_for(app.project.current());
    ui.label(
        RichText::new(format!(
            "Stage {} ({}) is led by {} by default.",
            app.project.current() + 1,
            STAGES[app.project.current()].0,
            lead.name()
        ))
        .small()
        .color(theme::MUTED),
    );
    ui.separator();

    let input_h = 92.0;
    let avail = ui.available_height() - input_h;
    egui::ScrollArea::vertical().max_height(avail.max(80.0)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
        if app.agents.log.is_empty() {
            ui.label(
                RichText::new(
                    "Ask for work on the open clip, for example:\n• Make Ren raise her sword on frame 120\n• Give Seed a red coat and darker outlines\n• Add an impact frame where the swords meet\n\nThe agent edits the project's files and you watch the changes land here.",
                )
                .color(theme::MUTED),
            );
        }
        for m in &app.agents.log {
            match m.kind {
                Kind::You => {
                    ui.add_space(6.0);
                    egui::Frame::new().fill(theme::ACCENT_DIM).inner_margin(8).corner_radius(8).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(&m.text).color(theme::TEXT));
                    });
                }
                Kind::Said => {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&m.who).small().strong().color(theme::ACCENT));
                    // Plain text: drop Markdown's bold and code marks.
                    ui.label(m.text.replace("**", "").replace('`', ""));
                }
                Kind::Tool => {
                    ui.label(RichText::new(format!("⚙ {}", m.text)).small().monospace().color(theme::GOOD));
                }
                Kind::Note => {
                    ui.label(RichText::new(&m.text).small().color(theme::MUTED));
                }
                Kind::Error => {
                    ui.label(RichText::new(&m.text).small().color(theme::WARN));
                }
            }
        }
        if let Some(run) = &app.agents.run {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(format!("{} is working…", run.agent.name())).color(theme::MUTED));
            });
        }
    });

    ui.separator();
    let busy = app.agents.running();
    let r = ui.add_enabled(
        !busy,
        egui::TextEdit::multiline(&mut app.agents.input)
            .hint_text(format!("Message {} (Enter sends, Shift+Enter for a new line)", app.agents.agent.name()))
            .desired_rows(2)
            .desired_width(f32::INFINITY),
    );
    let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
    if enter {
        // The Enter typed a newline into the box: drop it.
        while app.agents.input.ends_with('\n') {
            app.agents.input.pop();
        }
    }
    ui.horizontal(|ui| {
        if busy {
            if ui.button("■ Stop").clicked() {
                app.agents.stop();
            }
        } else if ui
            .add_enabled(!app.agents.input.trim().is_empty(), egui::Button::new(RichText::new("Send").strong()))
            .clicked()
            || enter
        {
            send(app);
        }
        if ui.small_button("New conversation").on_hover_text("Forget this agent's earlier messages").clicked() {
            app.agents.claude_session = None;
            app.agents.codex_session = None;
            app.agents.log.push(Msg { who: "Studio".into(), kind: Kind::Note, text: "New conversation.".into() });
        }
        ui.toggle_value(&mut app.agents.show_setup, "Setup");
    });
    if app.agents.show_setup {
        setup(app, ui);
    }
}

fn setup(app: &mut Studio, ui: &mut Ui) {
    egui::Frame::new().fill(theme::RAISED).inner_margin(8).corner_radius(6).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Agent commands").strong());
        ui.horizontal(|ui| {
            ui.label("Claude Code");
            ui.text_edit_singleline(&mut app.agents.claude_cmd);
        });
        ui.horizontal(|ui| {
            ui.label("Codex");
            ui.text_edit_singleline(&mut app.agents.codex_cmd);
        });
        ui.horizontal(|ui| {
            ui.label("Codex options");
            ui.text_edit_singleline(&mut app.agents.codex_args);
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Antigravity (or any MCP client): add this server in its MCP settings").strong());
        let entry = json!({ "mcpServers": { "kalaa": mcp_entry(&app.project.folder) } });
        let text = serde_json::to_string_pretty(&entry).unwrap_or_default();
        ui.label(RichText::new(&text).monospace().small());
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(text);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_claude_stream() {
        let init = json!({ "type": "system", "subtype": "init", "session_id": "abc" });
        assert!(matches!(claude_events(&init)[0], Event::Session(ref s) if s == "abc"));
        let msg = json!({ "type": "assistant", "message": { "content": [
            { "type": "text", "text": "On it." },
            { "type": "tool_use", "name": "mcp__kalaa__set_keys", "input": { "target": "objects.ren.pose.rightUpperArm" } } ] } });
        let ev = claude_events(&msg);
        assert!(matches!(ev[0], Event::Text(ref t) if t == "On it."));
        assert!(matches!(ev[1], Event::Tool(ref t) if t == "set keys objects.ren.pose.rightUpperArm"));
    }

    #[test]
    fn reads_codex_stream() {
        let ev = codex_events(&json!({ "type": "thread.started", "thread_id": "t1" }));
        assert!(matches!(ev[0], Event::Session(ref s) if s == "t1"));
        let ev =
            codex_events(&json!({ "type": "item.completed", "item": { "type": "agent_message", "text": "Done." } }));
        assert!(matches!(ev[0], Event::Text(ref t) if t == "Done."));
    }
}
