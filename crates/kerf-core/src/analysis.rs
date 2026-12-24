//! Pluggable analysis providers.
//!
//! Transcription (e.g. `whisper-rs` or an external service), scene detection,
//! and silence detection are abstracted behind traits so concrete engines can
//! be swapped in without touching the rest of the core.

use crate::engine::whisper;
use crate::error::{Error, Result};
use crate::model::{AnalysisKind, Asset, AssetAnalysis, Loudness, Rhythm, TimeRange, TranscriptSegment};

/// A step of an analysis pass, reported as it runs.
///
/// Analysis used to be a single opaque wait, which was tolerable while it was a
/// handful of ffmpeg passes. Transcription changes that: the first run may
/// download a few hundred megabytes and then spend minutes on inference, and a
/// spinner with no numbers on it is indistinguishable from a hang.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct AnalysisProgress {
    /// Machine-readable step name — `waiting` (queued behind a preview proxy),
    /// `silence`, `scenes`, `loudness`, `rhythm`, `download_model`, `transcribe`,
    /// `done`.
    pub stage: String,
    /// How far along this step is, when it can say. Steps that cannot report
    /// (a single ffmpeg pass that only ends) leave it `None`.
    pub fraction: Option<f64>,
    /// A short human-readable note, e.g. `"84 MB / 142 MB"`.
    pub detail: Option<String>,
}

impl AnalysisProgress {
    pub fn stage(stage: &str) -> Self {
        Self {
            stage: stage.to_string(),
            fraction: None,
            detail: None,
        }
    }

    pub fn with_fraction(stage: &str, fraction: f64) -> Self {
        Self {
            stage: stage.to_string(),
            fraction: Some(fraction.clamp(0.0, 1.0)),
            detail: None,
        }
    }
}

/// A progress sink for an analysis pass.
pub type ProgressFn<'a> = &'a mut dyn FnMut(AnalysisProgress);

/// Told about the analysis found so far — the patch of everything finished — after each
/// step that finishes, so a caller can cache it then rather than after the last.
pub type StepFn<'a> = &'a mut dyn FnMut(&AssetAnalysis);

/// What a step reports while it waits for the machine's heavy-job slot.
fn waiting(wait: crate::engine::cpu::Wait) -> AnalysisProgress {
    AnalysisProgress {
        stage: "waiting".to_string(),
        fraction: None,
        detail: Some(wait.message().to_string()),
    }
}

/// Wait for the heavy-job slot in this thread's lane (the background lane, under
/// `cpu::in_background` as analysis and refinement run), saying why through `progress`, and
/// give up if `cancel` turns true while queued.
fn wait_for_slot(progress: ProgressFn, cancel: CancelFn) -> Result<crate::engine::cpu::Lease> {
    crate::engine::cpu::lease_waiting(&mut |w| progress(waiting(w)), cancel)
}

/// Polled while an analysis pass runs; once it returns true the pass gives up
/// with [`Error::Cancelled`] instead of finishing.
///
/// Analysis is not a few seconds of ffmpeg any more — the first transcription
/// downloads a model and then runs inference for a good fraction of the media's
/// duration — so it has to be abandonable. The same shape as the export's
/// cancel callback.
pub type CancelFn<'a> = &'a dyn Fn() -> bool;

/// The no-op cancel, for callers that never abandon a pass.
pub(crate) const NEVER_CANCEL: CancelFn<'static> = &|| false;

/// Detects silent spans in an asset's audio. `cancel` is the pass's: a provider that runs a
/// child process polls it and returns [`Error::Cancelled`] once it is true, so Stop ends the
/// step in flight and not just the ones after it.
pub trait SilenceDetector: Send + Sync {
    fn detect_silence(&self, asset: &Asset, cancel: CancelFn) -> Result<Vec<TimeRange>>;
}

/// Detects scene-change timestamps in an asset's video (see [`SilenceDetector`] for `cancel`).
pub trait SceneDetector: Send + Sync {
    fn detect_scenes(&self, asset: &Asset, cancel: CancelFn) -> Result<Vec<f64>>;
}

/// Produces a timecoded transcript from an asset's audio.
///
/// Transcription is the one analysis step that can take minutes and, on its
/// first run, download a model — so unlike its siblings it reports progress.
pub trait Transcriber: Send + Sync {
    fn transcribe(&self, asset: &Asset, progress: ProgressFn, cancel: CancelFn) -> Result<Vec<TranscriptSegment>>;

    /// Whether [`Transcriber::transcribe`] already timed the words to the speech and labelled
    /// the speakers, from the audio it decoded anyway, so nothing need decode it again.
    fn refines(&self) -> bool {
        false
    }
}

/// Measures EBU R128 loudness of an asset's audio (`None` for silent / video-only
/// assets).
pub trait LoudnessAnalyzer: Send + Sync {
    fn measure(&self, asset: &Asset, cancel: CancelFn) -> Result<Option<Loudness>>;
}

/// Derives rhythm metadata — onset timestamps, tempo / beat grid, and the
/// speech/music class — from an asset's audio. One trait for the three results
/// because they share the decoded PCM: a provider can (and the ffmpeg one does)
/// produce all of them from a single decode.
pub trait RhythmAnalyzer: Send + Sync {
    fn analyze_rhythm(&self, asset: &Asset, cancel: CancelFn) -> Result<Rhythm>;
}

/// Silence detection backed by FFmpeg's `silencedetect` filter (run via the
/// `ffmpeg` binary, so no dev libraries are required).
pub struct FfmpegSilenceDetector {
    /// Threshold below which audio counts as silent, in dBFS (e.g. `-30.0`).
    pub noise_db: f64,
    /// Shortest silent span to report, in seconds.
    pub min_silence: f64,
}

impl Default for FfmpegSilenceDetector {
    fn default() -> Self {
        Self {
            noise_db: -30.0,
            min_silence: 0.5,
        }
    }
}

impl SilenceDetector for FfmpegSilenceDetector {
    fn detect_silence(&self, asset: &Asset, cancel: CancelFn) -> Result<Vec<TimeRange>> {
        crate::engine::detect_silence_cancellable(std::path::Path::new(&asset.path), self.noise_db, self.min_silence, cancel)
    }
}

/// Scene-change detection backed by FFmpeg's `select='gt(scene,t)'` filter. It reads the
/// asset's preview proxy when one is ready (and the original when not, or when it cannot be
/// read), see [`crate::project::Project::scoring_proxy`].
pub struct FfmpegSceneDetector {
    /// Scene-score threshold in `0.0..=1.0`; higher = fewer, stronger cuts.
    pub threshold: f64,
}

impl Default for FfmpegSceneDetector {
    fn default() -> Self {
        Self { threshold: 0.4 }
    }
}

impl SceneDetector for FfmpegSceneDetector {
    fn detect_scenes(&self, asset: &Asset, cancel: CancelFn) -> Result<Vec<f64>> {
        let proxy = crate::project::Project::scoring_proxy(asset);
        crate::engine::detect_scenes_preferring_cancellable(
            std::path::Path::new(&asset.path),
            proxy.as_deref(),
            self.threshold,
            cancel,
        )
    }
}

/// Loudness measurement backed by FFmpeg's `loudnorm` analysis pass (run via the
/// `ffmpeg` binary, so no dev libraries are required).
pub struct FfmpegLoudnessAnalyzer;

impl LoudnessAnalyzer for FfmpegLoudnessAnalyzer {
    fn measure(&self, asset: &Asset, cancel: CancelFn) -> Result<Option<Loudness>> {
        if !asset.has_audio() {
            return Ok(None);
        }
        let loudness = crate::engine::measure_loudness_cancellable(std::path::Path::new(&asset.path), cancel)?;
        // Silent material measures as non-finite LUFS, which is not meaningful
        // (and would not round-trip through JSON): treat it as no measurement.
        Ok(loudness.integrated_lufs.is_finite().then_some(loudness))
    }
}

/// Rhythm analysis (onsets, tempo, speech/music class) backed by light DSP on
/// PCM decoded once with the `ffmpeg` binary, so no dev libraries are required.
pub struct FfmpegRhythmAnalyzer {
    /// Onset adaptive-threshold std-dev multiplier; higher = fewer, stronger
    /// onsets.
    pub sensitivity: f64,
}

impl Default for FfmpegRhythmAnalyzer {
    fn default() -> Self {
        Self { sensitivity: 1.5 }
    }
}

impl RhythmAnalyzer for FfmpegRhythmAnalyzer {
    fn analyze_rhythm(&self, asset: &Asset, cancel: CancelFn) -> Result<Rhythm> {
        if !asset.has_audio() {
            return Ok(Rhythm::default());
        }
        crate::engine::analyze_rhythm_cancellable(std::path::Path::new(&asset.path), self.sensitivity, cancel)
    }
}

/// The rhythm of music Kerf composed: read off its score, which is exact because the audio was
/// made on the score's grid — never a detector's guess at audio whose tempo, bars and chords are
/// already known. No decode, so a re-analysis of composed music keeps what placing it wrote.
pub struct ScoreRhythm;

impl RhythmAnalyzer for ScoreRhythm {
    fn analyze_rhythm(&self, asset: &Asset, _cancel: CancelFn) -> Result<Rhythm> {
        let score = asset
            .music_score
            .as_ref()
            .ok_or_else(|| Error::InvalidArgument("that asset was not composed from a score".to_string()))?;
        score.rhythm(asset.duration)
    }
}

/// Report a model download as analysis progress, so the caller only ever sees
/// one progress shape. Shared by both whisper backends.
fn model_progress(progress: ProgressFn<'_>) -> impl FnMut(whisper::DownloadProgress) + '_ {
    |p: whisper::DownloadProgress| {
        let mb = |b: u64| format!("{:.0} MB", b as f64 / (1024.0 * 1024.0));
        progress(AnalysisProgress {
            stage: "download_model".to_string(),
            fraction: p.fraction(),
            detail: Some(match p.total {
                Some(total) => format!("{} / {}", mb(p.downloaded), mb(total)),
                None => mb(p.downloaded),
            }),
        });
    }
}

/// Speech-to-text through the `ffmpeg` binary's `whisper` filter (FFmpeg 8.0+,
/// built `--enable-whisper`).
///
/// This is the zero-toolchain backend: no dev libraries, no whisper.cpp build,
/// nothing linked into Kerf — the same "drive the binaries" bargain as the rest
/// of the CLI engine. It is only selected when
/// [`whisper::filter_available`] says the local ffmpeg actually has the filter.
pub struct WhisperFilterTranscriber {
    /// Spoken language hint (e.g. `"en"`); `None` lets whisper auto-detect.
    pub language: Option<String>,
}

impl Transcriber for WhisperFilterTranscriber {
    fn transcribe(&self, asset: &Asset, progress: ProgressFn, cancel: CancelFn) -> Result<Vec<TranscriptSegment>> {
        let model = whisper::ensure_model(&mut model_progress(progress), cancel)?;
        // After the download, which is not heavy work and must not hold the slot: the
        // inference below nests inside this lease.
        let _slot = wait_for_slot(progress, cancel)?;
        progress(AnalysisProgress::with_fraction("transcribe", 0.0));
        whisper::transcribe(
            std::path::Path::new(&asset.path),
            &model,
            self.language.as_deref(),
            asset.duration,
            &mut |f| progress(AnalysisProgress::with_fraction("transcribe", f)),
            cancel,
        )
    }
}

/// In-process speech-to-text via `whisper-rs`. Audio is decoded to 16 kHz mono
/// with the `ffmpeg` binary, then transcribed with a ggml model — which
/// [`whisper::ensure_model`] downloads on first use, so this needs no manual
/// setup either.
#[cfg(feature = "whisper")]
pub struct WhisperTranscriber {
    /// Spoken language hint (e.g. `"en"`); `None` detects it.
    pub language: Option<String>,
}

#[cfg(feature = "whisper")]
impl Transcriber for WhisperTranscriber {
    fn transcribe(&self, asset: &Asset, progress: ProgressFn, cancel: CancelFn) -> Result<Vec<TranscriptSegment>> {
        let model = whisper::ensure_model(&mut model_progress(progress), cancel)?;
        let _slot = wait_for_slot(progress, cancel)?;
        progress(AnalysisProgress::with_fraction("transcribe", 0.0));
        if cancel() {
            return Err(Error::Cancelled);
        }
        let samples = std::sync::Arc::new(crate::engine::decode_audio_16k_mono_cancellable(
            std::path::Path::new(&asset.path),
            cancel,
        )?);
        let language = self.language.clone();
        // In-process inference is as CPU-hungry as the ffmpeg filter backend, so
        // it takes the same heavy-job slot and the same share of the cores. The
        // lease is held here while the worker below does the work, which is what
        // the join makes safe.
        let cpu = crate::engine::cpu::lease_waiting(&mut |_| {}, cancel)?;
        let threads = cpu.threads();

        // whisper-rs wants a `'static` progress callback, and `full()` blocks
        // for the whole inference — so run it on a worker and pump percentages
        // back over a channel instead of holding a borrow across the call.
        let (tx, rx) = std::sync::mpsc::channel::<i32>();
        let audio = std::sync::Arc::clone(&samples);
        let worker = std::thread::spawn(move || run_whisper_rs(&audio, model, language, threads, tx));
        for pct in rx {
            progress(AnalysisProgress::with_fraction("transcribe", pct as f64 / 100.0));
        }
        let mut segments = worker
            .join()
            .map_err(|_| Error::Engine("whisper: transcription thread panicked".to_string()))??;
        progress(AnalysisProgress::with_fraction("transcribe", 1.0));
        if !segments.is_empty() {
            progress(refining());
            crate::transcript::refine(&samples, &mut segments);
        }
        Ok(segments)
    }

    fn refines(&self) -> bool {
        true
    }
}

/// The blocking whisper-rs inference, run on its own thread by
/// [`WhisperTranscriber::transcribe`]; `progress` receives 0..=100 percentages.
#[cfg(feature = "whisper")]
fn run_whisper_rs(
    samples: &[f32],
    model: std::path::PathBuf,
    language: Option<String>,
    threads: usize,
    progress: std::sync::mpsc::Sender<i32>,
) -> Result<Vec<TranscriptSegment>> {
    use crate::error::Error;
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    let ctx = WhisperContext::new_with_params(&model, WhisperContextParameters::default())
        .map_err(|e| Error::Engine(format!("whisper: failed to load model: {e}")))?;
    let mut state = ctx.create_state().map_err(|e| Error::Engine(format!("whisper: {e}")))?;

    // An English-only model has no other language to pick.
    let language = match language.filter(|l| l != "auto") {
        None if ctx.is_multilingual() => detect_language(&mut state, samples, threads).map(str::to_string),
        hint => hint,
    };

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    // whisper.cpp otherwise sizes its thread pool from the machine, not from
    // what Kerf was told it may use.
    params.set_n_threads(threads.clamp(1, i32::MAX as usize) as i32);
    if let Some(lang) = &language {
        params.set_language(Some(lang));
    }
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    // Per-token times, from which each segment's words are assembled.
    params.set_token_timestamps(true);
    // whisper-rs leaks this closure (`Box::into_raw`, never freed), so it only borrows the
    // sender: owned by it, the channel would never close and the caller would wait forever.
    let progress = std::rc::Rc::new(progress);
    let sender = std::rc::Rc::downgrade(&progress);
    params.set_progress_callback_safe(move |pct: i32| {
        if let Some(tx) = sender.upgrade() {
            // The receiver is gone only if the caller gave up; dropping is fine.
            let _ = tx.send(pct);
        }
    });

    state
        .full(params, samples)
        .map_err(|e| Error::Engine(format!("whisper: inference failed: {e}")))?;

    let eot = ctx.token_eot();
    let mut segments = Vec::new();
    for i in 0..state.full_n_segments() {
        let Some(segment) = state.get_segment(i) else { continue };
        // Lossy: a mid-word byte sequence whisper emitted badly should cost one
        // replacement character, not the whole transcript.
        let text = segment
            .to_str_lossy()
            .map_err(|e| Error::Engine(format!("whisper: {e}")))?
            .trim()
            .to_string();
        if text.is_empty() {
            continue;
        }
        // whisper timestamps are in centiseconds.
        let (start, end) = (
            segment.start_timestamp() as f64 / 100.0,
            segment.end_timestamp() as f64 / 100.0,
        );
        // Text tokens only: the special ones (end of text, timestamps, language…) sort after it.
        let tokens: Vec<crate::transcript::TokenTiming> = (0..segment.n_tokens())
            .filter_map(|t| segment.get_token(t))
            .filter(|t| t.token_id() < eot)
            .filter_map(|t| {
                let data = t.token_data();
                Some(crate::transcript::TokenTiming {
                    bytes: t.to_bytes().ok()?.to_vec(),
                    start: data.t0 as f64 / 100.0,
                    end: data.t1 as f64 / 100.0,
                    p: data.p,
                })
            })
            .collect();
        segments.push(TranscriptSegment {
            start,
            end,
            text,
            words: crate::transcript::words_from_tokens(&tokens, start, end),
            ..Default::default()
        });
    }
    Ok(segments)
}

/// The language spoken in `samples` (16 kHz mono). whisper's own detection hears the first 30 s
/// only, and a silent or musical opening gets an arbitrary answer, so this listens on through
/// the clip until it is sure.
#[cfg(feature = "whisper")]
fn detect_language(state: &mut whisper_rs::WhisperState, samples: &[f32], threads: usize) -> Option<&'static str> {
    let guesses = language_windows(samples).filter_map(|window| {
        state.pcm_to_mel(window, threads).ok()?;
        let (id, probs) = state.lang_detect(0, threads).ok()?;
        Some((id, *probs.get(id as usize)?))
    });
    let (id, confidence) = surest_language(guesses)?;
    let language = whisper_rs::get_lang_str(id)?;
    tracing::info!(language, confidence, "detected the spoken language");
    Some(language)
}

/// The 30 s stretches to detect the language on: the first, then others spread over the clip,
/// at most eight so that a long clip without speech costs little.
#[cfg(any(feature = "whisper", test))]
fn language_windows(samples: &[f32]) -> impl Iterator<Item = &[f32]> {
    const WINDOW: usize = 30 * 16_000;
    const MAX_WINDOWS: usize = 8;
    let step = samples.len().div_ceil(WINDOW * MAX_WINDOWS).max(1);
    samples.chunks(WINDOW).step_by(step)
}

/// The first `(language, probability)` whisper is sure of, else the likeliest. Speech measures
/// 0.87 and up with `tiny` and `base`; silence, noise and music mostly stay below 0.5.
#[cfg(any(feature = "whisper", test))]
fn surest_language(guesses: impl Iterator<Item = (i32, f32)>) -> Option<(i32, f32)> {
    const SURE: f32 = 0.8;
    let mut best: Option<(i32, f32)> = None;
    for guess in guesses {
        if best.is_none_or(|(_, p)| guess.1 > p) {
            best = Some(guess);
        }
        if guess.1 >= SURE {
            break;
        }
    }
    best
}

/// Which speech-to-text backend a transcription would use, and whether its model
/// is already on disk. Surfaced to the GUI and to an agent over MCP so the
/// reason a transcript is empty is visible rather than guessed at.
#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct TranscriptionStatus {
    /// `libwhisper` (in-process), `ffmpeg_filter`, or `none`.
    pub backend: String,
    /// Whether transcription can run at all in this build / install.
    pub available: bool,
    /// Whether transcription is one of the analyses that run by themselves (the
    /// Settings toggle). Off, nothing transcribes until you ask for it.
    pub enabled: bool,
    /// The whisper.cpp model name in use, when one is being managed for the
    /// user (`None` when `KERF_WHISPER_MODEL` names a file directly).
    pub model: Option<String>,
    /// The model file, once it is on disk.
    pub model_path: Option<String>,
    /// Whether that file is present. When false, the next transcription starts
    /// by downloading roughly `approx_download_bytes`.
    pub model_ready: bool,
    pub approx_download_bytes: Option<u64>,
    /// Every model that can be downloaded, smallest first.
    pub models: Vec<whisper::ModelInfo>,
    /// Why transcription is unavailable, when it is.
    pub reason: Option<String>,
}

/// Which analyses run **by themselves** — when media is imported — and which do not.
///
/// This is the switch behind Settings › Analysis (and the old "transcribe speech"
/// toggle, which is the `transcript` flag now). `enabled` is the master: off, nothing
/// is analyzed on import. The per-kind flags also decide what an `analyze_asset` call
/// that names no steps runs, so an agent cannot fetch a 148 MB speech model for
/// someone who turned transcription off — an explicit `steps` list overrides them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AutoAnalysis {
    /// Analyze new media on import at all.
    pub enabled: bool,
    pub silence: bool,
    pub scenes: bool,
    pub loudness: bool,
    pub rhythm: bool,
    pub transcript: bool,
}

impl Default for AutoAnalysis {
    fn default() -> Self {
        Self::ALL_ON
    }
}

impl AutoAnalysis {
    pub const ALL_ON: AutoAnalysis = AutoAnalysis {
        enabled: true,
        silence: true,
        scenes: true,
        loudness: true,
        rhythm: true,
        transcript: true,
    };

    /// Whether `kind` is one of the analyses that run by themselves.
    pub fn wants(&self, kind: AnalysisKind) -> bool {
        match kind {
            AnalysisKind::Silence => self.silence,
            AnalysisKind::Scenes => self.scenes,
            AnalysisKind::Loudness => self.loudness,
            AnalysisKind::Rhythm => self.rhythm,
            AnalysisKind::Transcript => self.transcript,
        }
    }

    /// The kinds that run by themselves, in pass order (empty when the master is off).
    pub fn kinds(&self) -> Vec<AnalysisKind> {
        if !self.enabled {
            return Vec::new();
        }
        AnalysisKind::ALL.into_iter().filter(|k| self.wants(*k)).collect()
    }

    /// The kinds the per-kind toggles allow, whatever the master says — what an
    /// `analyze_asset` call that names no steps runs.
    pub fn allowed_kinds(&self) -> Vec<AnalysisKind> {
        AnalysisKind::ALL.into_iter().filter(|k| self.wants(*k)).collect()
    }
}

static AUTO_ANALYSIS: std::sync::RwLock<AutoAnalysis> = std::sync::RwLock::new(AutoAnalysis::ALL_ON);

/// The automatic-analysis settings in force.
pub fn auto_analysis() -> AutoAnalysis {
    *AUTO_ANALYSIS.read().unwrap_or_else(|e| e.into_inner())
}

/// Put new automatic-analysis settings in force. A pass already running finishes what
/// it was doing.
pub fn set_auto_analysis(settings: AutoAnalysis) {
    *AUTO_ANALYSIS.write().unwrap_or_else(|e| e.into_inner()) = settings;
}

/// Whether a speech-to-text backend exists, and if not, why.
pub fn transcription_backend() -> std::result::Result<&'static str, String> {
    pick_backend(cfg!(feature = "whisper"), cpu_runs_whisper(), whisper::filter_available)
}

fn pick_backend(
    in_process: bool,
    cpu_ok: bool,
    filter_available: impl FnOnce() -> bool,
) -> std::result::Result<&'static str, String> {
    if in_process && cpu_ok {
        Ok("libwhisper")
    } else if filter_available() {
        Ok("ffmpeg_filter")
    } else {
        let in_process = if in_process {
            "this computer's processor is too old for the built-in whisper (it needs AVX2, FMA, F16C and BMI2 on \
             x86-64, fp16 and dotprod on arm64)"
        } else {
            "this build has no in-process whisper"
        };
        Err(format!(
            "no speech-to-text backend: {in_process}, and the `ffmpeg` binary has no `whisper` filter \
             (FFmpeg 8.0+ built with --enable-whisper)"
        ))
    }
}

/// Whether this CPU has what whisper.cpp was compiled for. A release pins that
/// (`.github/actions/whisper-toolchain`), and below it the first inference is an illegal
/// instruction, which takes the app down. A build without the pin is for the machine that made it.
fn cpu_runs_whisper() -> bool {
    if option_env!("GGML_NATIVE") != Some("OFF") {
        return true;
    }
    #[cfg(all(target_arch = "x86_64", not(target_os = "macos")))]
    let ok = std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
        && std::arch::is_x86_feature_detected!("f16c")
        && std::arch::is_x86_feature_detected!("bmi2");
    #[cfg(all(target_arch = "aarch64", target_os = "linux"))]
    let ok = std::arch::is_aarch64_feature_detected!("fp16") && std::arch::is_aarch64_feature_detected!("dotprod");
    #[cfg(not(any(
        all(target_arch = "x86_64", not(target_os = "macos")),
        all(target_arch = "aarch64", target_os = "linux")
    )))]
    let ok = true;
    ok
}

/// Describe the speech-to-text backend this build would use.
pub fn transcription_status() -> TranscriptionStatus {
    let (backend, available, reason) = match transcription_backend() {
        Ok(backend) => (backend, true, None),
        Err(reason) => ("none", false, Some(reason)),
    };
    let (model, model_path) = match whisper::configured_model() {
        whisper::ModelChoice::Named(name) => {
            let path = whisper::model_path(&name);
            (Some(name), path)
        }
        whisper::ModelChoice::File(path) => (None, Some(path)),
    };
    let ready = whisper::ready_model().is_some();
    TranscriptionStatus {
        backend: backend.to_string(),
        available,
        enabled: auto_analysis().transcript,
        approx_download_bytes: (!ready)
            .then(|| model.as_deref().and_then(whisper::model_info).map(|m| m.approx_bytes))
            .flatten(),
        model,
        model_path: model_path.map(|p| p.to_string_lossy().into_owned()),
        model_ready: ready,
        models: whisper::MODELS.to_vec(),
        reason,
    }
}

/// The transcript of a voiceover Kerf generated: its script, with the sentence
/// timings the synthesizer measured. Never a speech model's guess at audio whose
/// words are already known exactly.
struct VoiceoverScript;

impl Transcriber for VoiceoverScript {
    fn transcribe(&self, asset: &Asset, _progress: ProgressFn, _cancel: CancelFn) -> Result<Vec<TranscriptSegment>> {
        Ok(asset.voiceover.as_ref().map(|v| v.segments.clone()).unwrap_or_default())
    }
}

/// The progress a refinement reports while it works.
fn refining() -> AnalysisProgress {
    AnalysisProgress {
        stage: "transcribe".to_string(),
        fraction: None,
        detail: Some("timing words and labelling speakers".to_string()),
    }
}

/// Re-time a transcript's words to the speech energy and label its speakers, from one
/// 16 kHz mono decode of the asset (see [`crate::transcript`]). No model, so it is cheap next
/// to transcription, but it is a whole-file decode: it waits in the background lane for the
/// heavy-job slot (saying so through `progress`, giving up on `cancel`) and holds it. Static,
/// for a caller that has released the project lock.
pub fn refine_transcript_media(
    asset: &Asset,
    mut segments: Vec<TranscriptSegment>,
    progress: ProgressFn,
    cancel: CancelFn,
) -> Result<Vec<TranscriptSegment>> {
    crate::transcript::ensure_words(&mut segments);
    if segments.is_empty() || !asset.has_audio() {
        return Ok(segments);
    }
    crate::engine::cpu::in_background(|| {
        let _slot = wait_for_slot(progress, cancel)?;
        if cancel() {
            return Err(Error::Cancelled);
        }
        progress(refining());
        let audio = crate::engine::decode_audio_cancellable(
            std::path::Path::new(&asset.path),
            crate::transcript::SAMPLE_RATE,
            1,
            cancel,
        )?;
        if cancel() {
            return Err(Error::Cancelled);
        }
        crate::transcript::refine(&audio.samples, &mut segments);
        Ok(segments)
    })
}

/// A transcriber whose lines come back with their words timed to the speech and their
/// speakers labelled. A refinement that does not finish — a failed decode, or a cancel or a
/// long wait for the slot cut short — keeps the transcript, with words spread by character
/// share and no speakers: the transcription is the expensive part and is never thrown away.
struct Refined(Box<dyn Transcriber>);

impl Transcriber for Refined {
    fn transcribe(&self, asset: &Asset, progress: ProgressFn, cancel: CancelFn) -> Result<Vec<TranscriptSegment>> {
        let mut segments = self.0.transcribe(asset, progress, cancel)?;
        if self.0.refines() {
            crate::transcript::ensure_words(&mut segments);
            return Ok(segments);
        }
        match refine_transcript_media(asset, segments.clone(), progress, cancel) {
            Ok(refined) => Ok(refined),
            Err(e) => {
                if !matches!(e, Error::Cancelled) {
                    tracing::warn!(error = %e, "could not time words or label speakers; keeping the transcript");
                }
                crate::transcript::ensure_words(&mut segments);
                Ok(segments)
            }
        }
    }
}

/// A no-op provider returning empty results. Useful as a default and for tests.
pub struct NullAnalyzer;

impl SilenceDetector for NullAnalyzer {
    fn detect_silence(&self, _asset: &Asset, _cancel: CancelFn) -> Result<Vec<TimeRange>> {
        Ok(Vec::new())
    }
}

impl SceneDetector for NullAnalyzer {
    fn detect_scenes(&self, _asset: &Asset, _cancel: CancelFn) -> Result<Vec<f64>> {
        Ok(Vec::new())
    }
}

impl Transcriber for NullAnalyzer {
    fn transcribe(&self, _asset: &Asset, _progress: ProgressFn, _cancel: CancelFn) -> Result<Vec<TranscriptSegment>> {
        Ok(Vec::new())
    }
}

impl LoudnessAnalyzer for NullAnalyzer {
    fn measure(&self, _asset: &Asset, _cancel: CancelFn) -> Result<Option<Loudness>> {
        Ok(None)
    }
}

impl RhythmAnalyzer for NullAnalyzer {
    fn analyze_rhythm(&self, _asset: &Asset, _cancel: CancelFn) -> Result<Rhythm> {
        Ok(Rhythm::default())
    }
}

/// A transcriber for a build with no speech-to-text backend: asking it for a transcript
/// is an error that says why, where [`NullAnalyzer`] would answer "no speech".
struct UnavailableTranscriber(String);

impl Transcriber for UnavailableTranscriber {
    fn transcribe(&self, _asset: &Asset, _progress: ProgressFn, _cancel: CancelFn) -> Result<Vec<TranscriptSegment>> {
        Err(Error::Engine(self.0.clone()))
    }
}

/// A bundle of analysis providers to run against an asset.
pub struct AnalysisProviders<'a> {
    pub silence: &'a dyn SilenceDetector,
    pub scene: &'a dyn SceneDetector,
    pub transcriber: &'a dyn Transcriber,
    pub loudness: &'a dyn LoudnessAnalyzer,
    pub rhythm: &'a dyn RhythmAnalyzer,
}

impl<'a> AnalysisProviders<'a> {
    /// All providers wired to [`NullAnalyzer`].
    pub fn null(null: &'a NullAnalyzer) -> Self {
        Self {
            silence: null,
            scene: null,
            transcriber: null,
            loudness: null,
            rhythm: null,
        }
    }
}

/// The transcription backend for this build: the in-process one when the
/// `whisper` feature is compiled in and this CPU can run it, otherwise FFmpeg's
/// `whisper` filter when the local binary has it, otherwise nothing.
///
/// The in-process backend wins when both are present: it is the one Kerf ships,
/// so its behaviour is the same on every machine, whereas the filter's exists
/// only if whoever built that ffmpeg opted into it.
fn default_transcriber() -> Option<Box<dyn Transcriber>> {
    match transcription_backend() {
        #[cfg(feature = "whisper")]
        Ok("libwhisper") => Some(Box::new(WhisperTranscriber {
            language: configured_language(),
        })),
        Ok(_) => Some(Box::new(WhisperFilterTranscriber {
            language: configured_language(),
        })),
        Err(_) => None,
    }
}

/// The spoken-language hint from `KERF_WHISPER_LANGUAGE` (e.g. `de`); unset
/// means let whisper auto-detect.
fn configured_language() -> Option<String> {
    std::env::var("KERF_WHISPER_LANGUAGE").ok().filter(|l| !l.is_empty())
}

// ---- what is running, what failed ---------------------------------------------

/// What the session knows about an asset's analysis beyond what is cached: the step
/// running now and the steps whose last attempt failed (a cached analysis only holds
/// what succeeded).
#[derive(Default)]
struct Runs {
    running: Option<AnalysisKind>,
    failed: std::collections::HashMap<AnalysisKind, String>,
}

fn runs() -> std::sync::MutexGuard<'static, std::collections::HashMap<uuid::Uuid, Runs>> {
    static RUNS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<uuid::Uuid, Runs>>> = std::sync::OnceLock::new();
    RUNS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Marks a step as running for as long as it lives.
struct Running(uuid::Uuid);

impl Running {
    fn start(asset_id: uuid::Uuid, kind: AnalysisKind) -> Self {
        runs().entry(asset_id).or_default().running = Some(kind);
        Running(asset_id)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(r) = runs().get_mut(&self.0) {
            r.running = None;
        }
    }
}

fn note_result(asset_id: uuid::Uuid, kind: AnalysisKind, failure: Option<&str>) {
    let mut runs = runs();
    let entry = runs.entry(asset_id).or_default();
    match failure {
        Some(reason) => {
            entry.failed.insert(kind, reason.to_string());
        }
        None => {
            entry.failed.remove(&kind);
        }
    }
}

/// Where one kind of an asset's analysis stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisState {
    /// Ran, and is cached.
    Done,
    /// Has not run, and would on import.
    NotRun,
    /// Its step is running now.
    Running,
    /// The last attempt failed; `reason` says why.
    Failed,
    /// Has not run and will not by itself: switched off in Settings, or no backend.
    Off,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnalysisKindStatus {
    pub kind: AnalysisKind,
    pub state: AnalysisState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// An asset's analysis, kind by kind — what the bin's chips, the inspector and an
/// agent read. Always one entry per kind, in pass order.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnalysisStatus {
    pub asset_id: uuid::Uuid,
    pub kinds: Vec<AnalysisKindStatus>,
}

/// [`analysis_status`] from its parts (pure, unit-tested). Precedence: a running step
/// is running; cached data is done (and a stale failure is moot); then a recorded
/// failure; then off (switched off, the master off, or no backend); else not run.
fn status_from(
    asset_id: uuid::Uuid,
    stored: Option<&AssetAnalysis>,
    running: Option<AnalysisKind>,
    failed: &std::collections::HashMap<AnalysisKind, String>,
    auto: &AutoAnalysis,
    transcript_unavailable: Option<&str>,
) -> AnalysisStatus {
    let kinds = AnalysisKind::ALL
        .into_iter()
        .map(|kind| {
            let (state, reason) = if running == Some(kind) {
                (AnalysisState::Running, None)
            } else if stored.is_some_and(|a| a.done(kind)) {
                (AnalysisState::Done, None)
            } else if let Some(reason) = failed.get(&kind) {
                (AnalysisState::Failed, Some(reason.clone()))
            } else if kind == AnalysisKind::Transcript && transcript_unavailable.is_some() {
                (AnalysisState::Off, transcript_unavailable.map(str::to_string))
            } else if !auto.enabled {
                (AnalysisState::Off, Some("analysis on import is off in Settings".to_string()))
            } else if !auto.wants(kind) {
                (AnalysisState::Off, Some("switched off in Settings › Analysis".to_string()))
            } else {
                (AnalysisState::NotRun, None)
            };
            AnalysisKindStatus { kind, state, reason }
        })
        .collect();
    AnalysisStatus { asset_id, kinds }
}

/// The per-kind status of an asset's analysis, given what is cached for it.
pub fn analysis_status(asset_id: uuid::Uuid, stored: Option<&AssetAnalysis>) -> AnalysisStatus {
    let (running, failed) = {
        let runs = runs();
        runs.get(&asset_id).map(|r| (r.running, r.failed.clone())).unwrap_or_default()
    };
    let unavailable = transcription_backend().err();
    status_from(asset_id, stored, running, &failed, &auto_analysis(), unavailable.as_deref())
}

// ---- running steps ------------------------------------------------------------

/// What a run of analysis steps produced.
#[derive(Debug, Default)]
pub struct StepsRun {
    /// The results of the steps that **finished**, with those steps in `ran`: merge it
    /// into the cached analysis ([`AssetAnalysis::merge`]). A step that was cancelled or
    /// failed is not in it and changes nothing.
    pub patch: AssetAnalysis,
    /// Steps that failed, with why. The rest of the run carries on without them.
    pub failed: Vec<(AnalysisKind, String)>,
    /// The run was abandoned before it finished.
    pub cancelled: bool,
}

impl StepsRun {
    /// The patch as a result: cancelled is [`Error::Cancelled`], and a run in which every step
    /// failed is the first failure. A partial failure is the patch (the failures are in
    /// [`StepsRun::failed`] and the status).
    pub fn into_result(self) -> Result<AssetAnalysis> {
        if self.cancelled {
            return Err(Error::Cancelled);
        }
        if self.patch.ran.is_empty() {
            if let Some((kind, reason)) = self.failed.into_iter().next() {
                return Err(Error::Engine(format!("{} failed: {reason}", kind.name())));
            }
        }
        Ok(self.patch)
    }

    /// One line per failed step, for an error message or a log.
    pub fn failure_summary(&self) -> Option<String> {
        (!self.failed.is_empty()).then(|| {
            self.failed
                .iter()
                .map(|(kind, reason)| format!("{}: {reason}", kind.name()))
                .collect::<Vec<_>>()
                .join("; ")
        })
    }
}

/// The kinds a call that names no steps runs: the ones the per-kind toggles allow,
/// without transcription when there is no backend for it.
pub fn default_kinds() -> Vec<AnalysisKind> {
    let mut kinds = auto_analysis().allowed_kinds();
    if transcription_backend().is_err() {
        kinds.retain(|k| *k != AnalysisKind::Transcript);
    }
    kinds
}

/// The steps a request for `requested` (the [`default_kinds`] when `None`) actually runs on
/// `asset`: a file with no audio has none of silence, loudness, rhythm or speech to find, so
/// those are left out rather than run to nothing or fail, and a still image has nothing to
/// analyze at all. A synthesized sound effect has no picture, no rhythm worth reading and no
/// speech (whisper would only hallucinate words over a whoosh), so it keeps silence and loudness
/// only. An empty answer is an error that says why — a caller that names no steps
/// while everything is switched off, or one that asks a silent file for its speech, is told,
/// not handed an empty result.
pub fn resolve_steps(asset: &Asset, requested: Option<&[AnalysisKind]>) -> Result<Vec<AnalysisKind>> {
    if asset.is_image() {
        return Err(Error::InvalidArgument(format!(
            "{} is a still image: there is nothing to analyze",
            asset.name
        )));
    }
    let wanted = requested.map(<[AnalysisKind]>::to_vec).unwrap_or_else(default_kinds);
    let has_audio = asset.has_audio();
    let effect = asset.sound_effect.is_some();
    let kinds: Vec<AnalysisKind> = AnalysisKind::ALL
        .into_iter()
        .filter(|k| wanted.contains(k) && (has_audio || !k.needs_audio()) && !(effect && !k.fits_effect()))
        .collect();
    if !kinds.is_empty() {
        return Ok(kinds);
    }
    let named = || {
        AnalysisKind::ALL
            .into_iter()
            .filter(|k| wanted.contains(k))
            .map(|k| k.name())
            .collect::<Vec<_>>()
            .join(", ")
    };
    Err(Error::InvalidArgument(if wanted.is_empty() {
        "no analysis steps to run: every analysis is switched off in Settings › Analysis (name steps — silence, scenes, loudness, rhythm, transcript — to run them anyway)".to_string()
    } else if effect {
        format!(
            "{} is a synthesized sound effect, so {} cannot run on it; only silence and loudness apply",
            asset.name,
            named()
        )
    } else {
        format!(
            "{} has no audio, so {} cannot run on it; only scene detection applies",
            asset.name,
            named()
        )
    }))
}

/// Run `kinds` (the [`default_kinds`] when `None`, see [`resolve_steps`]) against an asset's
/// media with the default providers: FFmpeg silence / scene / loudness / rhythm detection, and
/// speech-to-text through whichever whisper backend this build has.
///
/// This is the heavy, ffmpeg-bound part of analysis, a free function so a caller
/// holding the shared `Project` lock can release it before running this and take it
/// again only to cache the result ([`crate::project::Project::merge_analysis`]).
///
/// Only the steps named run, in pass order, in the **background lane** of the heavy-job queue
/// (behind exports and preview proxies, saying so while they wait); the result is a patch
/// holding what they found, to merge into whatever is already cached. `on_step` hears the
/// patch after each step that finishes. The check for `cancel` lands between steps, while
/// queued, *and* inside transcription, where the wait is: a model download and then
/// inference for minutes.
pub fn analyze_asset_steps(
    asset: &Asset,
    kinds: Option<&[AnalysisKind]>,
    progress: ProgressFn,
    on_step: StepFn,
    cancel: CancelFn,
) -> Result<StepsRun> {
    let kinds = resolve_steps(asset, kinds)?;
    let silence = FfmpegSilenceDetector::default();
    let scene = FfmpegSceneDetector::default();
    let loudness = FfmpegLoudnessAnalyzer;
    let measured_rhythm = FfmpegRhythmAnalyzer::default();
    let rhythm: &dyn RhythmAnalyzer = if asset.music_score.is_some() {
        &ScoreRhythm
    } else {
        &measured_rhythm
    };

    // Built only when asked for: finding out whether the ffmpeg binary has the whisper
    // filter spawns it once, which a run that does not transcribe has no use for.
    let transcriber: Box<dyn Transcriber> = if !kinds.contains(&AnalysisKind::Transcript) {
        Box::new(NullAnalyzer)
    } else if asset.voiceover.is_some() {
        Box::new(Refined(Box::new(VoiceoverScript)))
    } else {
        match default_transcriber() {
            Some(t) => Box::new(Refined(t)),
            None => Box::new(UnavailableTranscriber(transcription_backend().err().unwrap_or_default())),
        }
    };
    let providers = AnalysisProviders {
        silence: &silence,
        scene: &scene,
        transcriber: transcriber.as_ref(),
        loudness: &loudness,
        rhythm,
    };
    Ok(analyze_steps(asset, &kinds, &providers, progress, on_step, cancel))
}

/// [`analyze_asset_steps`] over given providers (and the steps as given, unresolved).
pub fn analyze_steps(
    asset: &Asset,
    kinds: &[AnalysisKind],
    providers: &AnalysisProviders,
    progress: ProgressFn,
    on_step: StepFn,
    cancel: CancelFn,
) -> StepsRun {
    let run = crate::engine::cpu::in_background(|| run_steps(asset, kinds, providers, progress, on_step, cancel));
    crate::cache_cap::nudge();
    run
}

fn run_steps(
    asset: &Asset,
    kinds: &[AnalysisKind],
    providers: &AnalysisProviders,
    progress: ProgressFn,
    on_step: StepFn,
    cancel: CancelFn,
) -> StepsRun {
    let mut run = StepsRun {
        patch: AssetAnalysis {
            asset_id: asset.id,
            ..AssetAnalysis::default()
        },
        ..StepsRun::default()
    };
    for kind in AnalysisKind::ALL.into_iter().filter(|k| kinds.contains(k)) {
        if cancel() {
            run.cancelled = true;
            break;
        }
        // Wait for the machine's one heavy-job slot here rather than inside the step, so the
        // wait can be said out loud — "a preview proxy goes first" — and Stop works while the
        // step is still queued. The step's own lease then nests. Transcription takes its
        // own, after its model download, which is not heavy work and must not hold the slot
        // while it fetches.
        let _slot = if kind == AnalysisKind::Transcript {
            None
        } else {
            match wait_for_slot(progress, cancel) {
                Ok(slot) => Some(slot),
                Err(_) => {
                    run.cancelled = true;
                    break;
                }
            }
        };
        // Stopped while queued: do not start a whole-file pass the user has just abandoned.
        if cancel() {
            run.cancelled = true;
            break;
        }
        progress(AnalysisProgress::stage(match kind {
            AnalysisKind::Transcript => "transcribe",
            other => other.name(),
        }));
        let step = Running::start(asset.id, kind);
        let outcome = match kind {
            AnalysisKind::Silence => providers
                .silence
                .detect_silence(asset, cancel)
                .map(|v| run.patch.silence_segments = v),
            AnalysisKind::Scenes => providers
                .scene
                .detect_scenes(asset, cancel)
                .map(|v| run.patch.scene_changes = v),
            AnalysisKind::Loudness => providers.loudness.measure(asset, cancel).map(|v| run.patch.loudness = v),
            // One provider call for onsets + tempo + class: they share a single decode.
            AnalysisKind::Rhythm => providers.rhythm.analyze_rhythm(asset, cancel).map(|r| {
                run.patch.onsets = r.onsets;
                run.patch.tempo = r.tempo;
                run.patch.audio_class = r.audio_class;
                run.patch.music = r.music;
            }),
            AnalysisKind::Transcript => providers
                .transcriber
                .transcribe(asset, progress, cancel)
                .map(|v| run.patch.transcript = v),
        };
        drop(step);
        match outcome {
            Ok(()) => {
                note_result(asset.id, kind, None);
                run.patch.ran.push(kind);
                on_step(&run.patch);
            }
            Err(Error::Cancelled) => {
                run.cancelled = true;
                break;
            }
            Err(e) => {
                let reason = e.to_string();
                tracing::warn!(kind = kind.name(), error = %reason, "analysis step failed");
                note_result(asset.id, kind, Some(&reason));
                run.failed.push((kind, reason));
            }
        }
    }
    progress(AnalysisProgress::stage("done"));
    run
}

/// Run the default steps and return what they found (the whole of a first analysis).
/// Errors when the run was cancelled or no step finished.
pub fn analyze_asset_media(asset: &Asset) -> Result<AssetAnalysis> {
    analyze_asset_steps(asset, None, &mut |_| {}, &mut |_| {}, NEVER_CANCEL)?.into_result()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AudioClass, AudioClassification, Tempo};
    use std::collections::HashMap;
    use uuid::Uuid;

    fn asset() -> Asset {
        crate::engine::test_support::test_asset(vec![
            crate::engine::test_support::video_stream(1920, 1080, 30.0),
            crate::engine::test_support::audio_stream(48_000, 2),
        ])
    }

    #[test]
    fn a_cpu_below_the_whisper_baseline_falls_back_or_says_why() {
        assert_eq!(pick_backend(true, true, || unreachable!()), Ok("libwhisper"));
        assert_eq!(pick_backend(true, false, || true), Ok("ffmpeg_filter"));
        assert_eq!(pick_backend(false, true, || true), Ok("ffmpeg_filter"));
        assert!(pick_backend(true, false, || false).unwrap_err().contains("too old"));
        assert!(pick_backend(false, true, || false)
            .unwrap_err()
            .contains("no in-process whisper"));
    }

    #[test]
    fn composed_music_is_analysed_from_its_score_not_measured() {
        let score = crate::model::sample_song(crate::model::MusicStyle::Pop);
        let mut a = asset();
        a.duration = score.duration_s();
        a.music_score = Some(score);
        let r = ScoreRhythm.analyze_rhythm(&a, NEVER_CANCEL).unwrap();
        let tempo = r.tempo.unwrap();
        assert_eq!(tempo.bpm, 120.0);
        assert!(tempo.confidence >= 1.0 - 1e-9);
        assert_eq!(r.music.unwrap().bar_chroma.len(), 40);
        assert_eq!(r.audio_class.unwrap().class, AudioClass::Music);
        // Anything that was not composed is refused, so a detector's work is never replaced by it.
        assert!(ScoreRhythm.analyze_rhythm(&asset(), NEVER_CANCEL).is_err());
    }

    /// Providers that record which of them ran and answer with canned data — or fail.
    struct Fake {
        ran: std::sync::Mutex<Vec<&'static str>>,
        fail: Option<AnalysisKind>,
        cancel_at: Option<AnalysisKind>,
    }

    impl Fake {
        fn new() -> Self {
            Fake {
                ran: std::sync::Mutex::new(Vec::new()),
                fail: None,
                cancel_at: None,
            }
        }

        fn step(&self, kind: AnalysisKind) -> Result<()> {
            self.ran.lock().unwrap().push(kind.name());
            if self.cancel_at == Some(kind) {
                return Err(Error::Cancelled);
            }
            if self.fail == Some(kind) {
                return Err(Error::Engine(format!("{} broke", kind.name())));
            }
            Ok(())
        }
    }

    struct Probe<'a>(&'a Fake, AnalysisKind);

    impl SilenceDetector for Probe<'_> {
        fn detect_silence(&self, _: &Asset, _: CancelFn) -> Result<Vec<TimeRange>> {
            self.0.step(self.1)?;
            Ok(vec![TimeRange { start: 1.0, end: 2.0 }])
        }
    }
    impl SceneDetector for Probe<'_> {
        fn detect_scenes(&self, _: &Asset, _: CancelFn) -> Result<Vec<f64>> {
            self.0.step(self.1)?;
            Ok(vec![5.0, 9.0])
        }
    }
    impl LoudnessAnalyzer for Probe<'_> {
        fn measure(&self, _: &Asset, _: CancelFn) -> Result<Option<Loudness>> {
            self.0.step(self.1)?;
            Ok(Some(Loudness {
                integrated_lufs: -16.0,
                loudness_range: 5.0,
                true_peak_dbtp: -1.0,
                threshold_lufs: -26.0,
            }))
        }
    }
    impl RhythmAnalyzer for Probe<'_> {
        fn analyze_rhythm(&self, _: &Asset, _: CancelFn) -> Result<Rhythm> {
            self.0.step(self.1)?;
            Ok(Rhythm {
                onsets: vec![0.5],
                tempo: Some(Tempo {
                    bpm: 120.0,
                    beats: vec![0.0, 0.5],
                    downbeats: Vec::new(),
                    confidence: 0.9,
                }),
                audio_class: Some(AudioClassification {
                    class: AudioClass::Music,
                    confidence: 0.8,
                }),
                music: None,
            })
        }
    }
    impl Transcriber for Probe<'_> {
        fn transcribe(&self, _: &Asset, _: ProgressFn, _: CancelFn) -> Result<Vec<TranscriptSegment>> {
            self.0.step(self.1)?;
            Ok(vec![TranscriptSegment {
                start: 0.0,
                end: 1.0,
                text: "hello".to_string(),
                ..Default::default()
            }])
        }
    }

    fn run(fake: &Fake, asset: &Asset, kinds: &[AnalysisKind]) -> StepsRun {
        let (si, sc, lo, rh, tr) = (
            Probe(fake, AnalysisKind::Silence),
            Probe(fake, AnalysisKind::Scenes),
            Probe(fake, AnalysisKind::Loudness),
            Probe(fake, AnalysisKind::Rhythm),
            Probe(fake, AnalysisKind::Transcript),
        );
        let providers = AnalysisProviders {
            silence: &si,
            scene: &sc,
            transcriber: &tr,
            loudness: &lo,
            rhythm: &rh,
        };
        analyze_steps(asset, kinds, &providers, &mut |_| {}, &mut |_| {}, NEVER_CANCEL)
    }

    /// The pass's cancel reaches the provider that is running, not only the gaps between steps:
    /// a whole-file ffmpeg read used to run on to its end after Stop.
    #[test]
    fn the_language_is_the_first_sure_guess_else_the_likeliest() {
        let mut asked = 0;
        let intro_then_speech = [(0, 0.4), (2, 0.99), (0, 1.0)].into_iter().inspect(|_| asked += 1);
        assert_eq!(surest_language(intro_then_speech), Some((2, 0.99)));
        assert_eq!(asked, 2);
        assert_eq!(surest_language([(0, 0.3), (2, 0.6), (5, 0.5)].into_iter()), Some((2, 0.6)));
        assert_eq!(surest_language(std::iter::empty()), None);
    }

    #[test]
    fn language_detection_listens_across_the_clip_in_few_windows() {
        let secs = |s: usize| vec![0.0_f32; s * 16_000];
        let lens = |s: &[f32]| language_windows(s).map(|w| w.len() / 16_000).collect::<Vec<_>>();
        assert_eq!(lens(&secs(10)), [10]);
        assert_eq!(lens(&secs(70)), [30, 30, 10]);
        assert_eq!(lens(&secs(240)).len(), 8);
        assert_eq!(lens(&secs(270)).len(), 5);
        assert_eq!(lens(&secs(3600)).len(), 8);
        assert!(lens(&[]).is_empty());
    }

    #[test]
    fn a_running_step_is_handed_the_cancel_and_stops_when_it_trips() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        let _gate = crate::engine::cpu::test_lock();
        struct Slow;
        impl SilenceDetector for Slow {
            fn detect_silence(&self, _: &Asset, cancel: CancelFn) -> Result<Vec<TimeRange>> {
                let started = Instant::now();
                while !cancel() {
                    if started.elapsed() > Duration::from_secs(20) {
                        return Ok(vec![TimeRange { start: 0.0, end: 1.0 }]);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(Error::Cancelled)
            }
        }
        let stop = AtomicBool::new(false);
        let null = NullAnalyzer;
        let mut providers = AnalysisProviders::null(&null);
        providers.silence = &Slow;
        let started = Instant::now();
        let run = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(150));
                stop.store(true, Ordering::SeqCst);
            });
            analyze_steps(
                &asset(),
                &[AnalysisKind::Silence, AnalysisKind::Scenes],
                &providers,
                &mut |_| {},
                &mut |_| {},
                &|| stop.load(Ordering::SeqCst),
            )
        });
        assert!(run.cancelled, "the step in flight ended the pass");
        assert!(run.patch.ran.is_empty() && run.failed.is_empty());
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    }

    #[test]
    fn only_the_named_steps_run_and_in_pass_order() {
        let _gate = crate::engine::cpu::test_lock();
        let fake = Fake::new();
        let a = asset();
        let out = run(&fake, &a, &[AnalysisKind::Transcript, AnalysisKind::Silence]);
        assert_eq!(
            *fake.ran.lock().unwrap(),
            ["silence", "transcript"],
            "pass order, nothing else"
        );
        assert_eq!(out.patch.ran, [AnalysisKind::Silence, AnalysisKind::Transcript]);
        assert_eq!(out.patch.silence_segments.len(), 1);
        assert_eq!(out.patch.transcript.len(), 1);
        assert!(out.patch.scene_changes.is_empty() && out.patch.loudness.is_none());
        assert!(out.failed.is_empty() && !out.cancelled);
    }

    #[test]
    fn a_partial_result_merges_without_wiping_the_other_kinds() {
        let _gate = crate::engine::cpu::test_lock();
        let a = asset();
        // Everything cached from an earlier full pass…
        let mut cached = run(&Fake::new(), &a, &AnalysisKind::ALL).patch;
        assert_eq!(cached.done_kinds(), AnalysisKind::ALL);
        // …then silence is re-run and finds nothing this time, and loudness is untouched.
        struct Quiet;
        impl SilenceDetector for Quiet {
            fn detect_silence(&self, _: &Asset, _: CancelFn) -> Result<Vec<TimeRange>> {
                Ok(Vec::new())
            }
        }
        let null = NullAnalyzer;
        let mut providers = AnalysisProviders::null(&null);
        providers.silence = &Quiet;
        let patch = analyze_steps(
            &a,
            &[AnalysisKind::Silence],
            &providers,
            &mut |_| {},
            &mut |_| {},
            NEVER_CANCEL,
        )
        .patch;
        cached.merge(&patch);
        assert!(cached.silence_segments.is_empty(), "the re-run replaced silence");
        assert_eq!(cached.scene_changes, [5.0, 9.0], "scenes kept");
        assert!(cached.loudness.is_some() && cached.tempo.is_some() && !cached.transcript.is_empty());
        assert!(cached.done(AnalysisKind::Silence), "ran and found nothing is still done");
    }

    #[test]
    fn a_failed_step_is_reported_and_the_rest_still_land() {
        let _gate = crate::engine::cpu::test_lock();
        let mut fake = Fake::new();
        fake.fail = Some(AnalysisKind::Scenes);
        let a = asset();
        let out = run(&fake, &a, &AnalysisKind::ALL);
        assert_eq!(out.failed.len(), 1);
        assert_eq!(out.failed[0].0, AnalysisKind::Scenes);
        assert!(out.failed[0].1.contains("scenes broke"));
        assert_eq!(
            out.patch.ran,
            [
                AnalysisKind::Silence,
                AnalysisKind::Loudness,
                AnalysisKind::Rhythm,
                AnalysisKind::Transcript
            ]
        );
        assert!(out.patch.scene_changes.is_empty());
        assert!(out.failure_summary().unwrap().starts_with("scenes:"));
        // …and the session remembers it, until a later run succeeds.
        let status = analysis_status(a.id, Some(&out.patch));
        let scenes = status.kinds.iter().find(|k| k.kind == AnalysisKind::Scenes).unwrap();
        assert_eq!(scenes.state, AnalysisState::Failed);
        assert!(scenes.reason.as_ref().unwrap().contains("broke"));
        let ok = run(&Fake::new(), &a, &[AnalysisKind::Scenes]);
        assert!(ok.failed.is_empty());
        let status = analysis_status(a.id, Some(&ok.patch));
        assert_eq!(
            status.kinds.iter().find(|k| k.kind == AnalysisKind::Scenes).unwrap().state,
            AnalysisState::Done
        );
    }

    #[test]
    fn a_step_says_it_is_waiting_for_a_proxy_and_does_not_start_until_the_proxy_is_done() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        // Every wait here is on a condition, bounded: a stuck run fails with what it was waiting for.
        fn until(what: &str, mut done: impl FnMut() -> bool) {
            let start = Instant::now();
            while !done() {
                assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        let _gate = crate::engine::cpu::test_lock();
        // A preview proxy is queued: analysis that starts now goes behind it, and says so.
        let reservation = crate::engine::cpu::reserve();
        let stages = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, Option<String>)>::new()));
        let fake = std::sync::Arc::new(Fake::new());
        // How often the queued step looked at the gate (it polls its cancel on every look).
        let looks = std::sync::Arc::new(AtomicUsize::new(0));
        let worker = {
            let (seen, fake, looks) = (stages.clone(), fake.clone(), looks.clone());
            let asset = asset();
            std::thread::spawn(move || {
                let (si, sc, lo, rh, tr) = (
                    Probe(&fake, AnalysisKind::Silence),
                    Probe(&fake, AnalysisKind::Scenes),
                    Probe(&fake, AnalysisKind::Loudness),
                    Probe(&fake, AnalysisKind::Rhythm),
                    Probe(&fake, AnalysisKind::Transcript),
                );
                let providers = AnalysisProviders {
                    silence: &si,
                    scene: &sc,
                    transcriber: &tr,
                    loudness: &lo,
                    rhythm: &rh,
                };
                analyze_steps(
                    &asset,
                    &[AnalysisKind::Silence],
                    &providers,
                    &mut |p| seen.lock().unwrap().push((p.stage, p.detail)),
                    &mut |_| {},
                    &|| {
                        looks.fetch_add(1, Ordering::SeqCst);
                        false
                    },
                )
            })
        };
        until("the step to say it is waiting", || !stages.lock().unwrap().is_empty());
        // It has been round the gate twice more since saying so (the first look can be the immediate
        // re-poll after the announcement, so two make a full poll interval), and the proxy still has
        // the slot: the step is queued, not started.
        let looked = looks.load(Ordering::SeqCst);
        until("the queued step to look at the gate twice more", || {
            looks.load(Ordering::SeqCst) >= looked + 2
        });
        {
            let said = stages.lock().unwrap();
            assert_eq!(
                said.len(),
                1,
                "only the wait was announced, the step has not started: {said:?}"
            );
            assert_eq!(said[0].0, "waiting");
            assert!(said[0].1.as_deref().unwrap().contains("proxy"), "{said:?}");
        }
        assert!(fake.ran.lock().unwrap().is_empty(), "the step ran before the proxy was done");
        // The proxy takes the slot, finishes, and the analysis goes.
        drop(reservation.lease());
        until("the analysis to finish", || worker.is_finished());
        let run = worker.join().unwrap();
        assert_eq!(run.patch.ran, [AnalysisKind::Silence]);
        assert_eq!(*fake.ran.lock().unwrap(), ["silence"]);
        // Any other test's job that takes the slot first makes it say it waits for that job too
        // (the gate is shared by the whole test process), so only the order of the stages is pinned.
        let mut said: Vec<String> = stages.lock().unwrap().iter().map(|(s, _)| s.clone()).collect();
        said.dedup();
        assert_eq!(said, ["waiting", "silence", "done"]);
    }

    /// A step stopped while it is still queued behind another job never starts: not at the
    /// start of the loop, not in the queue, and not in the instant the slot comes free.
    #[test]
    fn stop_works_while_a_step_is_queued_and_a_stopped_step_never_starts_its_pass() {
        let _gate = crate::engine::cpu::test_lock();
        let held = crate::engine::cpu::lease();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stages = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let fake = std::sync::Arc::new(Fake::new());
        let worker = {
            let (cancel, stages, fake) = (cancel.clone(), stages.clone(), fake.clone());
            let a = asset();
            std::thread::spawn(move || {
                let (si, sc, lo, rh, tr) = (
                    Probe(&fake, AnalysisKind::Silence),
                    Probe(&fake, AnalysisKind::Scenes),
                    Probe(&fake, AnalysisKind::Loudness),
                    Probe(&fake, AnalysisKind::Rhythm),
                    Probe(&fake, AnalysisKind::Transcript),
                );
                let providers = AnalysisProviders {
                    silence: &si,
                    scene: &sc,
                    transcriber: &tr,
                    loudness: &lo,
                    rhythm: &rh,
                };
                analyze_steps(
                    &a,
                    &[AnalysisKind::Silence, AnalysisKind::Scenes],
                    &providers,
                    &mut |p| stages.lock().unwrap().push(p.stage),
                    &mut |_| {},
                    &|| cancel.load(std::sync::atomic::Ordering::SeqCst),
                )
            })
        };
        let start = std::time::Instant::now();
        while stages.lock().unwrap().is_empty() {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(10),
                "the queued step said nothing"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(stages.lock().unwrap()[0], "waiting", "it says it is queued");
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let run = worker.join().unwrap();
        drop(held);
        assert!(run.cancelled && run.patch.ran.is_empty());
        assert!(
            fake.ran.lock().unwrap().is_empty(),
            "no pass ran: {:?}",
            fake.ran.lock().unwrap()
        );
    }

    #[test]
    fn a_stop_that_lands_as_the_slot_comes_free_does_not_start_the_pass() {
        let _gate = crate::engine::cpu::test_lock();
        let fake = Fake::new();
        // The slot is free, so the queue wait never polls the flag: the loop's check before the
        // wait is the first call and the one right after the slot is taken the second. Stop on
        // the second.
        let calls = std::cell::Cell::new(0);
        let (si, sc, lo, rh, tr) = (
            Probe(&fake, AnalysisKind::Silence),
            Probe(&fake, AnalysisKind::Scenes),
            Probe(&fake, AnalysisKind::Loudness),
            Probe(&fake, AnalysisKind::Rhythm),
            Probe(&fake, AnalysisKind::Transcript),
        );
        let providers = AnalysisProviders {
            silence: &si,
            scene: &sc,
            transcriber: &tr,
            loudness: &lo,
            rhythm: &rh,
        };
        let run = analyze_steps(
            &asset(),
            &[AnalysisKind::Silence],
            &providers,
            &mut |_| {},
            &mut |_| {},
            &|| {
                calls.set(calls.get() + 1);
                calls.get() >= 2
            },
        );
        assert!(run.cancelled);
        assert!(fake.ran.lock().unwrap().is_empty(), "the pass started after the stop");
    }

    #[test]
    fn the_caller_hears_the_analysis_after_each_step_that_finishes() {
        let _gate = crate::engine::cpu::test_lock();
        let fake = Fake::new();
        let (si, sc, lo, rh, tr) = (
            Probe(&fake, AnalysisKind::Silence),
            Probe(&fake, AnalysisKind::Scenes),
            Probe(&fake, AnalysisKind::Loudness),
            Probe(&fake, AnalysisKind::Rhythm),
            Probe(&fake, AnalysisKind::Transcript),
        );
        let providers = AnalysisProviders {
            silence: &si,
            scene: &sc,
            transcriber: &tr,
            loudness: &lo,
            rhythm: &rh,
        };
        let mut heard: Vec<Vec<AnalysisKind>> = Vec::new();
        analyze_steps(
            &asset(),
            &[AnalysisKind::Silence, AnalysisKind::Scenes, AnalysisKind::Loudness],
            &providers,
            &mut |_| {},
            &mut |so_far| heard.push(so_far.ran.clone()),
            NEVER_CANCEL,
        );
        // Each call carries everything finished so far, so a cache written after each one holds
        // the cheap results while the slow ones run.
        assert_eq!(
            heard,
            [
                vec![AnalysisKind::Silence],
                vec![AnalysisKind::Silence, AnalysisKind::Scenes],
                vec![AnalysisKind::Silence, AnalysisKind::Scenes, AnalysisKind::Loudness]
            ]
        );
    }

    #[test]
    fn a_file_with_no_audio_is_not_asked_for_sound_and_nothing_to_run_is_an_error() {
        let _gate = crate::engine::cpu::test_lock();
        use crate::engine::test_support::{img_asset, test_asset, video_stream};
        let silent = test_asset(vec![video_stream(1920, 1080, 30.0)]);
        // Named steps: the audio ones are left out, scene detection stays.
        assert_eq!(
            resolve_steps(&silent, Some(&AnalysisKind::ALL)).unwrap(),
            [AnalysisKind::Scenes],
            "silent b-roll gets no silence, loudness, rhythm or transcript to fail on"
        );
        // Only audio steps named: an error that says why, not an empty run.
        let err = resolve_steps(&silent, Some(&[AnalysisKind::Transcript, AnalysisKind::Silence]))
            .unwrap_err()
            .to_string();
        assert!(err.contains("no audio") && err.contains("silence, transcript"), "{err}");
        // A file with sound keeps everything named, in pass order.
        let with_sound = asset();
        assert_eq!(
            resolve_steps(&with_sound, Some(&[AnalysisKind::Transcript, AnalysisKind::Rhythm])).unwrap(),
            [AnalysisKind::Rhythm, AnalysisKind::Transcript]
        );
        // A still has nothing to analyze.
        let still = img_asset(Uuid::new_v4());
        assert!(resolve_steps(&still, Some(&AnalysisKind::ALL))
            .unwrap_err()
            .to_string()
            .contains("still image"));
        // Nothing named and nothing switched on: told so, with the way out.
        let off = AutoAnalysis {
            silence: false,
            scenes: false,
            loudness: false,
            rhythm: false,
            transcript: false,
            ..AutoAnalysis::default()
        };
        let previous = auto_analysis();
        set_auto_analysis(off);
        let none = resolve_steps(&with_sound, None);
        set_auto_analysis(previous);
        let err = none.unwrap_err().to_string();
        assert!(
            err.contains("switched off in Settings") && err.contains("name steps"),
            "{err}"
        );
    }

    #[test]
    fn a_synthesized_sound_effect_keeps_silence_and_loudness_only() {
        let _gate = crate::engine::cpu::test_lock();
        let mut effect = crate::engine::test_support::test_asset(vec![crate::engine::test_support::audio_stream(48_000, 2)]);
        effect.sound_effect = Some(crate::model::SfxSpec::new(crate::model::SfxKind::Whoosh));
        assert_eq!(
            resolve_steps(&effect, Some(&AnalysisKind::ALL)).unwrap(),
            [AnalysisKind::Silence, AnalysisKind::Loudness],
            "no speech to hear (whisper would invent words over a whoosh), no picture, no beat"
        );
        let err = resolve_steps(&effect, Some(&[AnalysisKind::Transcript, AnalysisKind::Scenes]))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("synthesized sound effect") && err.contains("scenes, transcript"),
            "{err}"
        );
        effect.sound_effect = None;
        assert_eq!(
            resolve_steps(&effect, Some(&AnalysisKind::ALL)).unwrap().len(),
            AnalysisKind::ALL.len(),
            "ordinary audio keeps every step"
        );
    }

    #[test]
    fn a_run_where_everything_fails_is_an_error() {
        let _gate = crate::engine::cpu::test_lock();
        let mut fake = Fake::new();
        fake.fail = Some(AnalysisKind::Silence);
        let err = run(&fake, &asset(), &[AnalysisKind::Silence]).into_result().unwrap_err();
        assert!(err.to_string().contains("silence failed"), "{err}");
    }

    #[test]
    fn a_cancelled_step_caches_nothing_and_ends_the_run() {
        let _gate = crate::engine::cpu::test_lock();
        let mut fake = Fake::new();
        fake.cancel_at = Some(AnalysisKind::Loudness);
        let out = run(&fake, &asset(), &AnalysisKind::ALL);
        assert!(out.cancelled);
        // What finished before the cancel is kept; the cancelled step and the rest are not.
        assert_eq!(out.patch.ran, [AnalysisKind::Silence, AnalysisKind::Scenes]);
        assert!(out.patch.loudness.is_none() && out.patch.transcript.is_empty());
        assert_eq!(
            *fake.ran.lock().unwrap(),
            ["silence", "scenes", "loudness"],
            "nothing ran after it"
        );
        assert!(matches!(out.into_result(), Err(Error::Cancelled)));

        // Cancelled before the first step: nothing ran at all.
        let fake = Fake::new();
        let a = asset();
        let (si, sc, lo, rh, tr) = (
            Probe(&fake, AnalysisKind::Silence),
            Probe(&fake, AnalysisKind::Scenes),
            Probe(&fake, AnalysisKind::Loudness),
            Probe(&fake, AnalysisKind::Rhythm),
            Probe(&fake, AnalysisKind::Transcript),
        );
        let providers = AnalysisProviders {
            silence: &si,
            scene: &sc,
            transcriber: &tr,
            loudness: &lo,
            rhythm: &rh,
        };
        let out = analyze_steps(&a, &AnalysisKind::ALL, &providers, &mut |_| {}, &mut |_| {}, &|| true);
        assert!(out.cancelled && out.patch.ran.is_empty() && fake.ran.lock().unwrap().is_empty());
    }

    #[test]
    fn an_analysis_cached_before_kinds_were_recorded_counts_its_data_as_done() {
        // The JSON of an older cache: no `ran` field.
        let legacy: AssetAnalysis = serde_json::from_str(&format!(
            r#"{{"asset_id":"{}","silence_segments":[{{"start":1.0,"end":2.0}}],"scene_changes":[],"transcript":[],"loudness":null,"onsets":[],"tempo":null,"audio_class":null}}"#,
            Uuid::new_v4()
        ))
        .unwrap();
        assert!(legacy.ran.is_empty());
        assert_eq!(legacy.done_kinds(), [AnalysisKind::Silence]);
        // Nothing is written for the field until a step records itself.
        assert!(!serde_json::to_string(&legacy).unwrap().contains("\"ran\""));
        // A step run on top keeps the legacy kind done and records the new one.
        let mut merged = legacy;
        merged.merge(&AssetAnalysis {
            ran: vec![AnalysisKind::Scenes],
            scene_changes: vec![3.0],
            ..AssetAnalysis::default()
        });
        assert_eq!(merged.done_kinds(), [AnalysisKind::Silence, AnalysisKind::Scenes]);
        assert_eq!(merged.silence_segments.len(), 1, "silence untouched");
        let back: AssetAnalysis = serde_json::from_str(&serde_json::to_string(&merged).unwrap()).unwrap();
        assert_eq!(back.done_kinds(), merged.done_kinds());
    }

    #[test]
    fn step_names_parse_with_the_aliases_an_agent_tries() {
        assert_eq!(AnalysisKind::parse("Transcription"), Some(AnalysisKind::Transcript));
        assert_eq!(AnalysisKind::parse("tempo"), Some(AnalysisKind::Rhythm));
        assert_eq!(AnalysisKind::parse("scene_changes"), Some(AnalysisKind::Scenes));
        assert_eq!(AnalysisKind::parse("video"), None);
        assert_eq!(
            AnalysisKind::parse_list(&["transcript", "silence", "silence"]).unwrap(),
            [AnalysisKind::Silence, AnalysisKind::Transcript],
            "pass order, no repeats"
        );
        assert_eq!(AnalysisKind::parse_list(&["all"]).unwrap(), AnalysisKind::ALL);
        let err = AnalysisKind::parse_list(&["silence", "colour"]).unwrap_err().to_string();
        assert!(err.contains("`colour`") && err.contains("transcript"), "{err}");
        assert!(AnalysisKind::parse_list::<&str>(&[]).is_err());
        // The wire names serialize as the aliases-free form.
        assert_eq!(serde_json::to_string(&AnalysisKind::Transcript).unwrap(), "\"transcript\"");
        assert_eq!(
            serde_json::from_str::<AnalysisKind>("\"transcription\"").unwrap(),
            AnalysisKind::Transcript
        );
    }

    #[test]
    fn the_automatic_set_follows_the_toggles_and_the_master_only_governs_import() {
        let mut auto = AutoAnalysis::default();
        assert_eq!(auto.kinds(), AnalysisKind::ALL);
        auto.transcript = false;
        auto.scenes = false;
        assert_eq!(
            auto.kinds(),
            [AnalysisKind::Silence, AnalysisKind::Loudness, AnalysisKind::Rhythm]
        );
        auto.enabled = false;
        assert!(auto.kinds().is_empty(), "master off: nothing on import");
        assert_eq!(
            auto.allowed_kinds(),
            [AnalysisKind::Silence, AnalysisKind::Loudness, AnalysisKind::Rhythm],
            "…but a call that names no steps still honours the per-kind toggles"
        );
        // An older settings file with none of the fields reads as everything on.
        let read: AutoAnalysis = serde_json::from_str("{}").unwrap();
        assert_eq!(read, AutoAnalysis::ALL_ON);
        let read: AutoAnalysis = serde_json::from_str(r#"{"transcript": false}"#).unwrap();
        assert!(read.enabled && read.silence && !read.transcript);
    }

    #[test]
    fn the_status_names_one_state_per_kind() {
        let id = Uuid::new_v4();
        let stored = AssetAnalysis {
            asset_id: id,
            ran: vec![AnalysisKind::Silence, AnalysisKind::Scenes],
            ..AssetAnalysis::default()
        };
        let mut failed = HashMap::new();
        failed.insert(AnalysisKind::Loudness, "ffmpeg exited with 1".to_string());
        // Rhythm is running; transcription is switched off.
        let auto = AutoAnalysis {
            transcript: false,
            ..AutoAnalysis::default()
        };
        let status = status_from(id, Some(&stored), Some(AnalysisKind::Rhythm), &failed, &auto, None);
        let of = |k: AnalysisKind| status.kinds.iter().find(|s| s.kind == k).unwrap();
        assert_eq!(status.kinds.len(), 5);
        assert_eq!(of(AnalysisKind::Silence).state, AnalysisState::Done);
        assert_eq!(of(AnalysisKind::Scenes).state, AnalysisState::Done);
        assert_eq!(of(AnalysisKind::Loudness).state, AnalysisState::Failed);
        assert!(of(AnalysisKind::Loudness).reason.as_ref().unwrap().contains("exited"));
        assert_eq!(of(AnalysisKind::Rhythm).state, AnalysisState::Running);
        assert_eq!(of(AnalysisKind::Transcript).state, AnalysisState::Off);
        assert!(of(AnalysisKind::Transcript).reason.as_ref().unwrap().contains("Settings"));

        // Nothing cached, everything on: all "not run"; master off: all "off".
        let none = status_from(id, None, None, &HashMap::new(), &AutoAnalysis::default(), None);
        assert!(none.kinds.iter().all(|k| k.state == AnalysisState::NotRun));
        let master_off = AutoAnalysis {
            enabled: false,
            ..AutoAnalysis::default()
        };
        let off = status_from(id, None, None, &HashMap::new(), &master_off, None);
        assert!(off.kinds.iter().all(|k| k.state == AnalysisState::Off));
        // A done kind stays done whatever the toggles say, and a failure that a later success
        // cached over is moot.
        let done = status_from(id, Some(&stored), None, &failed, &master_off, None);
        assert_eq!(done.kinds[0].state, AnalysisState::Done);
        // No backend: off, with the reason, and not "not run".
        let nobackend = status_from(
            id,
            None,
            None,
            &HashMap::new(),
            &AutoAnalysis::default(),
            Some("no speech-to-text backend"),
        );
        assert_eq!(nobackend.kinds[4].state, AnalysisState::Off);
        assert_eq!(nobackend.kinds[4].reason.as_deref(), Some("no speech-to-text backend"));
        assert_eq!(nobackend.kinds[0].state, AnalysisState::NotRun);
    }

    struct Canned;

    impl Transcriber for Canned {
        fn transcribe(&self, _: &Asset, _: ProgressFn, _: CancelFn) -> Result<Vec<TranscriptSegment>> {
            Ok(vec![TranscriptSegment {
                start: 0.0,
                end: 2.0,
                text: "hello there".into(),
                ..Default::default()
            }])
        }
    }

    /// A refinement that does not finish — stopped while queued, or a decode that fails (the
    /// asset's file is not there) — keeps the finished transcription, with estimated words.
    #[test]
    fn a_refinement_that_does_not_finish_keeps_the_transcription() {
        let mut a = asset();
        a.path = "/no-such-kerf-refine.wav".into();
        let stopped: CancelFn = &|| true;
        for cancel in [stopped, NEVER_CANCEL] {
            let out = Refined(Box::new(Canned)).transcribe(&a, &mut |_| {}, cancel).unwrap();
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].words.len(), 2);
            assert!(out[0].words.iter().all(|w| w.estimated));
            assert_eq!(out[0].speaker, None);
        }
        assert!(matches!(
            refine_transcript_media(&a, Canned.transcribe(&a, &mut |_| {}, stopped).unwrap(), &mut |_| {}, stopped),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn refining_a_silent_asset_only_estimates_its_words() {
        let a = crate::engine::test_support::test_asset(vec![crate::engine::test_support::video_stream(1920, 1080, 30.0)]);
        let lines = Canned.transcribe(&a, &mut |_| {}, NEVER_CANCEL).unwrap();
        let out = refine_transcript_media(&a, lines, &mut |_| {}, &|| true).unwrap();
        assert_eq!(out[0].words.len(), 2);
        assert_eq!(out[0].speaker, None);
    }

    /// whisper-rs never frees the progress closure, so the sender must not live in it: the pump in
    /// `WhisperTranscriber::transcribe` ends only when the channel closes. The model is whisper.cpp's
    /// "empty model for testing" (a header, no weights), and audio under 100 ms returns before
    /// inference, so this needs no download.
    #[cfg(feature = "whisper")]
    #[test]
    fn the_progress_channel_closes_when_in_process_transcription_ends() {
        let model = std::env::temp_dir().join(format!("kerf-empty-model-{}.bin", Uuid::new_v4()));
        let mut bytes = 0x6767_6d6c_u32.to_le_bytes().to_vec();
        let hparams = [51_864, 1500, 64, 1, 4, 448, 64, 1, 4, 80, 1];
        let (n_mel, n_fft, vocab) = (80, 201, 0);
        for v in hparams.into_iter().chain([n_mel, n_fft]) {
            bytes.extend(i32::to_le_bytes(v));
        }
        bytes.resize(bytes.len() + (n_mel * n_fft) as usize * size_of::<f32>(), 0);
        bytes.extend(i32::to_le_bytes(vocab));
        std::fs::write(&model, bytes).unwrap();

        let (tx, rx) = std::sync::mpsc::channel();
        let out = run_whisper_rs(&[0.0; 800], model.clone(), None, 1, tx);
        let _ = std::fs::remove_file(&model);
        assert!(out.unwrap().is_empty());
        assert_eq!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected));
    }

    /// The refinement through the real ffmpeg decode: a 48 kHz stereo WAV with a tone in two
    /// stretches comes back with its estimated words tightened to the tone and one speaker.
    #[test]
    #[ignore = "drives the ffmpeg binary"]
    fn refining_decodes_the_asset_and_tightens_its_words() {
        let dir = std::env::temp_dir().join(format!("kerf-refine-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("speech.wav");
        let rate = 48_000u32;
        let mut samples = Vec::new();
        for i in 0..3 * rate as usize {
            let t = i as f32 / rate as f32;
            let v = if (0.5..1.0).contains(&t) || (1.5..2.5).contains(&t) {
                0.3 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()
            } else {
                0.0001
            };
            samples.extend([v, v]);
        }
        crate::engine::write_wav(&path, &crate::engine::AudioBuffer::new(rate, 2, samples)).unwrap();
        let mut a = asset();
        a.path = path.to_string_lossy().into_owned();
        let line = TranscriptSegment {
            start: 0.0,
            end: 3.0,
            text: "hello there".into(),
            ..Default::default()
        };
        let out = refine_transcript_media(&a, vec![line], &mut |_| {}, NEVER_CANCEL).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let words = &out[0].words;
        assert_eq!(words.len(), 2);
        assert!(words[0].start >= 0.49 && words[1].end <= 2.51, "{words:?}");
        assert_eq!(out[0].speaker.as_deref(), Some("S1"));
    }
}
