//! Final renders in the background: each job opens its own GPU device, renders every frame of a clip at full
//! quality and pipes them to ffmpeg, while the Studio stays responsive.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use kalaa_anim::Clip;
use kalaa_render::headless::Headless;
use kalaa_render::stage::Stage;
use kalaa_render::SceneFile;

#[derive(Clone, Debug, PartialEq)]
pub enum JobState {
    Running,
    Done(f32),
    Failed(String),
    Cancelled,
}

pub struct Job {
    pub name: String,
    pub out: PathBuf,
    pub total: u32,
    pub done: Arc<AtomicU32>,
    pub cancel: Arc<AtomicBool>,
    pub state: Arc<Mutex<JobState>>,
}

pub struct Settings {
    pub width: u32,
    pub height: u32,
    pub from_s: f32,
    pub to_s: f32,
    /// Supersampling for finals (the shot's own `render_scale` when None).
    pub render_scale: Option<f32>,
    /// A sound track to mux into the video.
    pub audio: Option<PathBuf>,
}

impl Job {
    pub fn start(clip: Clip, base_dir: PathBuf, out: PathBuf, s: Settings) -> Self {
        let fps = clip.fps.clamp(1.0, 120.0);
        let first = (s.from_s.max(0.0) * fps).round() as u32;
        let last = ((s.to_s.min(clip.duration_s) * fps).round() as u32).min(clip.frames()).max(first + 1);
        let job = Job {
            name: out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            out: out.clone(),
            total: last - first,
            done: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(JobState::Running)),
        };
        let (done, cancel, state) = (job.done.clone(), job.cancel.clone(), job.state.clone());
        std::thread::spawn(move || {
            let started = Instant::now();
            let result = render(&clip, &base_dir, &out, &s, first, last, &done, &cancel);
            *state.lock().unwrap() = match result {
                Ok(()) if cancel.load(Ordering::Relaxed) => JobState::Cancelled,
                Ok(()) => JobState::Done(started.elapsed().as_secs_f32()),
                Err(e) => JobState::Failed(e),
            };
        });
        job
    }

    pub fn state(&self) -> JobState {
        self.state.lock().unwrap().clone()
    }
}

#[allow(clippy::too_many_arguments)]
fn render(
    clip: &Clip,
    base_dir: &Path,
    out: &Path,
    s: &Settings,
    first: u32,
    last: u32,
    done: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let fps = clip.fps.clamp(1.0, 120.0);
    let (w, h) = (s.width.max(16) & !1, s.height.max(16) & !1);
    let mut gpu = Headless::new().ok_or("no GPU adapter found")?;
    let mut stage = Stage::new(base_dir);
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}")]).args([
        "-framerate",
        &fps.to_string(),
        "-i",
        "-",
    ]);
    if let Some(a) = &s.audio {
        cmd.args(["-ss", &format!("{:.3}", first as f32 / fps), "-i"]).arg(a).args([
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-shortest",
        ]);
    }
    cmd.args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "16", "-movflags", "+faststart"]).arg(out);
    let mut ffmpeg = cmd
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start ffmpeg ({e}): install it and make sure it is on the PATH"))?;
    let mut pipe = ffmpeg.stdin.take().unwrap();
    // Spring bones need the frames before the first one rendered: run from a second earlier.
    let warm = ((first as f32 / fps - 1.0).max(0.0) * fps) as u32;
    for f in warm..last {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let t = f as f32 / fps;
        let shot = clip.shot_at(t)?;
        let file = SceneFile::from_json(&shot.to_string()).map_err(|e| format!("frame {f}: {e}"))?;
        let (scene, mut style) =
            stage.frame(&gpu.device, &gpu.queue, &mut gpu.renderer, &file, t).map_err(|e| format!("frame {f}: {e}"))?;
        if f < first {
            continue;
        }
        if let Some(r) = s.render_scale {
            style.render_scale = r;
        }
        let (rgba, _) = gpu.render(w, h, &scene, &style);
        if pipe.write_all(&rgba).is_err() {
            break;
        }
        done.fetch_add(1, Ordering::Relaxed);
    }
    drop(pipe);
    let output = ffmpeg.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() && !cancel.load(Ordering::Relaxed) {
        return Err(format!("ffmpeg failed: {}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    Ok(())
}
