//! The production pipeline: twelve stages, each ending at a gate the director approves, sends back with notes,
//! or retakes. Kept in `kalaa-studio.json` in the project folder, so agents and people see the same state.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const STAGES: [(&str, &str, &str); 12] = [
    ("Develop", "greenlight", "Bible, style sheet, logline and synopsis"),
    ("Script", "script lock", "Scenes with numbered dialogue"),
    ("Storyboard", "board approved", "A frame per cut and the cut list"),
    ("Voices + animatic", "animatic lock", "Temp voices and the animatic at full length"),
    ("Characters", "model approval", "Every character on-model in Kalaa, with expressions"),
    ("Sets and colour", "sets and colour", "Sets, props, colour models and the colour script"),
    ("Layout", "layout check", "Camera and staging per cut"),
    ("Animation", "dailies", "Blocking, splined and polished animation per cut"),
    ("Effects", "effects review", "Slashes, impact frames, speed lines, particles"),
    ("Lighting + comp", "look approval", "Lighting and compositing per sequence"),
    ("Render + edit", "picture lock", "Final frames, cut together"),
    ("Sound + delivery", "final sign-off", "Voices, music, effects, mix and masters"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    #[default]
    NotStarted,
    InProgress,
    /// Waiting at its gate for the director.
    Review,
    Approved,
    /// Sent back with notes.
    Notes,
    Retake,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::NotStarted => "not started",
            Status::InProgress => "in progress",
            Status::Review => "waiting for you",
            Status::Approved => "approved",
            Status::Notes => "notes",
            Status::Retake => "retake",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StageState {
    pub status: Status,
    /// Who or what is working on it (an agent's name, or a person).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lead: String,
    /// What is waiting at the gate, in a line.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub submission: String,
    /// The gate's history: decisions and notes, newest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub stages: Vec<StageState>,
    /// The clip to open with the project, relative to its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_clip: Option<PathBuf>,
    #[serde(skip)]
    pub folder: PathBuf,
}

pub const FILE: &str = "kalaa-studio.json";

impl Project {
    /// Open the project in `folder`, or start one there (not written until saved).
    pub fn open(folder: &Path) -> Self {
        let mut p: Project = std::fs::read_to_string(folder.join(FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        // Absolute, so agents started in the folder and the MCP server agree on every path.
        p.folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        if p.title.is_empty() {
            p.title = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or("Kalaa project".into());
        }
        p.stages.resize_with(STAGES.len(), StageState::default);
        p
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let path = self.folder.join(FILE);
        std::fs::write(&path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The first stage not yet approved: where the production is.
    pub fn current(&self) -> usize {
        self.stages.iter().position(|s| s.status != Status::Approved).unwrap_or(STAGES.len() - 1)
    }

    /// Put a stage's work up at its gate for the director (what an agent does when it finishes a stage).
    pub fn submit(&mut self, stage: usize, summary: &str, lead: &str) {
        let s = &mut self.stages[stage];
        s.status = Status::Review;
        s.submission = summary.to_string();
        if !lead.is_empty() {
            s.lead = lead.to_string();
        }
        let who = if lead.is_empty() { String::new() } else { format!(" by {lead}") };
        s.log.push(format!("Submitted{who}: {summary}"));
    }

    pub fn decide(&mut self, stage: usize, status: Status, note: &str) {
        let s = &mut self.stages[stage];
        s.status = status;
        let what = if s.submission.is_empty() { String::new() } else { format!(" ({})", s.submission) };
        let line = match status {
            Status::Approved => format!("Approved{what}"),
            Status::Notes => format!("Notes{what}: {note}"),
            Status::Retake => format!("Retake{what}: {note}"),
            other => format!("{}{what}", other.label()),
        };
        s.log.push(line.trim_end_matches(": ").to_string());
        if status == Status::Approved {
            s.submission.clear();
            if let Some(next) = self.stages.get_mut(stage + 1) {
                if next.status == Status::NotStarted {
                    next.status = Status::InProgress;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approving_moves_the_production_on() {
        let mut p = Project::open(Path::new("/nonexistent-kalaa-folder"));
        assert_eq!(p.current(), 0);
        p.stages[0].submission = "bible v2".into();
        p.decide(0, Status::Approved, "");
        assert_eq!(p.current(), 1);
        assert_eq!(p.stages[1].status, Status::InProgress);
        assert_eq!(p.stages[0].log, vec!["Approved (bible v2)".to_string()]);
        p.decide(1, Status::Notes, "tighten act two");
        assert_eq!(p.stages[1].log[0], "Notes: tighten act two");
    }
}
