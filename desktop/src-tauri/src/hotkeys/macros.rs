//! Sequential, cancellable macro executor (PRD §6.5).
//!
//! A macro is the step list of a hotkey. Steps run in order; `Wait` sleeps on the tokio timer.
//! Panic and "stop all" cancel every running macro through a shared [`MacroCancel`].
//! Non-wait steps may touch disk (decoding a clip), so they run on the blocking pool.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use sounder_model::MacroStep;
use tokio::sync::watch;

/// Upper bound for a single `Wait` step.
pub const MAX_WAIT_MS: u32 = 60_000;

/// The side effects a macro can have. Implemented by the app core; mocked in tests.
pub trait MacroTarget: Send + Sync + 'static {
    /// Play a clip. `guarded` applies the spam guard (single-step macros behave like a tile press).
    fn play_clip(&self, clip_id: &str, guarded: bool);
    /// Stop one clip.
    fn stop_clip(&self, clip_id: &str);
    /// Play a random visible clip from a collection. Returns the clip it picked (whether or not
    /// it started), so releasing the hotkey can stop it; `None` when nothing could be picked.
    fn play_random(&self, collection_id: &str, guarded: bool) -> Option<String>;
    /// Stop every clip (does not cancel macros).
    fn stop_all_clips(&self);
    /// Switch the active voice preset.
    fn set_preset(&self, preset_id: &str);
    /// Toggle voice FX.
    fn toggle_fx(&self);
    /// Enable/disable voice FX.
    fn set_fx(&self, enabled: bool);
    /// Toggle the mic mute.
    fn toggle_mic_mute(&self);
    /// Set the soundboard volume (dB).
    fn set_soundboard_volume(&self, db: f32);
    /// Change the soundboard volume by `delta_db`.
    fn adjust_soundboard_volume(&self, delta_db: f32);
    /// Ask connected decks to show a page.
    fn switch_deck_page(&self, page_id: &str);
    /// Spam-guard admission for a whole multi-step macro. `Err(retry_after_ms)` when refused.
    fn admit(&self) -> Result<(), u32>;
    /// Called when [`MacroTarget::admit`] refused the macro.
    fn rate_limited(&self, retry_after_ms: u32);
}

/// Broadcast cancellation for all running macros.
#[derive(Debug)]
pub struct MacroCancel {
    tx: watch::Sender<u64>,
}

impl Default for MacroCancel {
    fn default() -> Self {
        Self::new()
    }
}

impl MacroCancel {
    /// Create a canceller.
    pub fn new() -> Self {
        let (tx, _rx) = watch::channel(0);
        Self { tx }
    }

    /// A token that becomes cancelled at the next [`MacroCancel::cancel_all`].
    pub fn token(&self) -> CancelToken {
        let rx = self.tx.subscribe();
        let start = *rx.borrow();
        CancelToken { rx, start }
    }

    /// Cancel every macro started before this call.
    pub fn cancel_all(&self) {
        self.tx.send_modify(|g| *g = g.wrapping_add(1));
    }
}

/// Cancellation token held by one running macro.
#[derive(Debug, Clone)]
pub struct CancelToken {
    rx: watch::Receiver<u64>,
    start: u64,
}

impl CancelToken {
    /// True once cancelled.
    pub fn is_cancelled(&self) -> bool {
        *self.rx.borrow() != self.start
    }

    /// Resolves when cancelled (never, if the canceller is gone).
    pub async fn cancelled(&mut self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            if self.rx.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

/// How a macro run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroOutcome {
    /// Every step ran.
    Completed,
    /// Cancelled by panic / stop all.
    Cancelled,
    /// The spam guard refused the macro before it started.
    RateLimited(u32),
}

fn is_play(step: &MacroStep) -> bool {
    matches!(step, MacroStep::PlayClip { .. } | MacroStep::PlayRandom { .. })
}

/// Multi-step macros that play clips pass the spam guard once, up front.
pub fn needs_admission(steps: &[MacroStep]) -> bool {
    steps.len() > 1 && steps.iter().any(is_play)
}

/// Clips a macro run picked at random (its `PlayRandom` steps), in order. Shared between the
/// run and the hotkey release, which stops them like the `PlayClip` clips.
pub type StartedClips = Arc<Mutex<Vec<String>>>;

/// Whether the macro plays clips (its release must stop hold-to-play clips).
pub fn has_play_steps(steps: &[MacroStep]) -> bool {
    steps.iter().any(is_play)
}

/// Clip ids of the macro's `PlayClip` steps (released when the hotkey is released, which
/// stops hold-to-play clips). `PlayRandom` picks are recorded per run in [`StartedClips`].
pub fn played_clip_ids(steps: &[MacroStep]) -> Vec<String> {
    steps
        .iter()
        .filter_map(|s| match s {
            MacroStep::PlayClip { clip_id } => Some(clip_id.clone()),
            _ => None,
        })
        .collect()
}

/// Run one step; returns the clip a `PlayRandom` step picked.
fn exec_step<T: MacroTarget + ?Sized>(target: &T, step: &MacroStep, guarded: bool) -> Option<String> {
    match step {
        MacroStep::PlayClip { clip_id } => target.play_clip(clip_id, guarded),
        MacroStep::StopClip { clip_id } => target.stop_clip(clip_id),
        MacroStep::PlayRandom { collection_id } => return target.play_random(collection_id, guarded),
        MacroStep::StopAll => target.stop_all_clips(),
        MacroStep::SetPreset { preset_id } => target.set_preset(preset_id),
        MacroStep::ToggleFx => target.toggle_fx(),
        MacroStep::SetFx { enabled } => target.set_fx(*enabled),
        MacroStep::ToggleMicMute => target.toggle_mic_mute(),
        MacroStep::SetSoundboardVolume { db } => target.set_soundboard_volume(*db),
        MacroStep::AdjustSoundboardVolume { delta_db } => target.adjust_soundboard_volume(*delta_db),
        MacroStep::SwitchDeckPage { page_id } => target.switch_deck_page(page_id),
        MacroStep::Wait { .. } => {}
    }
    None
}

/// Run `steps` in order against `target` until done or cancelled. Clips picked by `PlayRandom`
/// steps are appended to `started` as they are played.
pub async fn run_macro<T: MacroTarget + ?Sized>(
    target: Arc<T>,
    steps: Arc<Vec<MacroStep>>,
    mut cancel: CancelToken,
    started: StartedClips,
) -> MacroOutcome {
    if cancel.is_cancelled() {
        return MacroOutcome::Cancelled;
    }
    let single = steps.len() == 1;
    if needs_admission(&steps)
        && let Err(retry) = target.admit()
    {
        target.rate_limited(retry);
        return MacroOutcome::RateLimited(retry);
    }
    for (index, step) in steps.iter().enumerate() {
        if cancel.is_cancelled() {
            return MacroOutcome::Cancelled;
        }
        if let MacroStep::Wait { ms } = step {
            let wait = Duration::from_millis(u64::from((*ms).min(MAX_WAIT_MS)));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = cancel.cancelled() => return MacroOutcome::Cancelled,
            }
            continue;
        }
        let t = target.clone();
        let s = steps.clone();
        let picks = started.clone();
        let joined = tokio::task::spawn_blocking(move || {
            if let Some(clip_id) = exec_step(&*t, &s[index], single) {
                picks.lock().push(clip_id);
            }
        })
        .await;
        if let Err(e) = joined {
            tracing::warn!("macro step {index} failed: {e}");
        }
    }
    MacroOutcome::Completed
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::Instant;

    #[derive(Default)]
    struct Rec {
        log: Mutex<Vec<(String, u128)>>,
        refuse: Option<u32>,
        start: Mutex<Option<Instant>>,
    }

    impl Rec {
        fn push(&self, s: String) {
            let start = *self.start.lock().get_or_insert_with(Instant::now);
            self.log.lock().push((s, start.elapsed().as_millis()));
        }
        fn names(&self) -> Vec<String> {
            self.log.lock().iter().map(|(s, _)| s.clone()).collect()
        }
    }

    impl MacroTarget for Rec {
        fn play_clip(&self, clip_id: &str, guarded: bool) {
            self.push(format!("play {clip_id} {guarded}"));
        }
        fn stop_clip(&self, clip_id: &str) {
            self.push(format!("stop {clip_id}"));
        }
        fn play_random(&self, collection_id: &str, guarded: bool) -> Option<String> {
            self.push(format!("random {collection_id} {guarded}"));
            (collection_id != "col_empty").then(|| format!("{collection_id}_pick"))
        }
        fn stop_all_clips(&self) {
            self.push("stopall".into());
        }
        fn set_preset(&self, preset_id: &str) {
            self.push(format!("preset {preset_id}"));
        }
        fn toggle_fx(&self) {
            self.push("togglefx".into());
        }
        fn set_fx(&self, enabled: bool) {
            self.push(format!("fx {enabled}"));
        }
        fn toggle_mic_mute(&self) {
            self.push("togglemute".into());
        }
        fn set_soundboard_volume(&self, db: f32) {
            self.push(format!("vol {db}"));
        }
        fn adjust_soundboard_volume(&self, delta_db: f32) {
            self.push(format!("adj {delta_db}"));
        }
        fn switch_deck_page(&self, page_id: &str) {
            self.push(format!("page {page_id}"));
        }
        fn admit(&self) -> Result<(), u32> {
            match self.refuse {
                Some(r) => Err(r),
                None => Ok(()),
            }
        }
        fn rate_limited(&self, retry_after_ms: u32) {
            self.push(format!("limited {retry_after_ms}"));
        }
    }

    fn all_steps() -> Vec<MacroStep> {
        vec![
            MacroStep::SetPreset { preset_id: "p_robot".into() },
            MacroStep::SetFx { enabled: true },
            MacroStep::PlayClip { clip_id: "c_1".into() },
            MacroStep::Wait { ms: 500 },
            MacroStep::PlayRandom { collection_id: "col_1".into() },
            MacroStep::StopClip { clip_id: "c_1".into() },
            MacroStep::ToggleFx,
            MacroStep::ToggleMicMute,
            MacroStep::SetSoundboardVolume { db: -6.0 },
            MacroStep::AdjustSoundboardVolume { delta_db: 2.0 },
            MacroStep::SwitchDeckPage { page_id: "favorites".into() },
            MacroStep::StopAll,
        ]
    }

    #[tokio::test(start_paused = true)]
    async fn runs_all_steps_in_order_with_waits() {
        let rec = Arc::new(Rec::default());
        let cancel = MacroCancel::new();
        let out = run_macro(rec.clone(), Arc::new(all_steps()), cancel.token(), StartedClips::default()).await;
        assert_eq!(out, MacroOutcome::Completed);
        assert_eq!(
            rec.names(),
            vec![
                "preset p_robot",
                "fx true",
                "play c_1 false",
                "random col_1 false",
                "stop c_1",
                "togglefx",
                "togglemute",
                "vol -6",
                "adj 2",
                "page favorites",
                "stopall"
            ]
        );
        let log = rec.log.lock();
        let before = log.iter().find(|(s, _)| s == "play c_1 false").map(|(_, t)| *t).unwrap_or(0);
        let after = log.iter().find(|(s, _)| s.starts_with("random")).map(|(_, t)| *t).unwrap_or(0);
        assert!(after - before >= 500, "wait not honoured: {before} -> {after}");
    }

    #[tokio::test(start_paused = true)]
    async fn single_play_step_is_guarded_and_not_admitted() {
        let rec = Arc::new(Rec { refuse: Some(900), ..Default::default() });
        let steps = vec![MacroStep::PlayClip { clip_id: "c_9".into() }];
        assert!(!needs_admission(&steps));
        let out = run_macro(rec.clone(), Arc::new(steps), MacroCancel::new().token(), StartedClips::default()).await;
        assert_eq!(out, MacroOutcome::Completed);
        assert_eq!(rec.names(), vec!["play c_9 true"]);
    }

    #[tokio::test(start_paused = true)]
    async fn multi_step_refused_by_spam_guard() {
        let rec = Arc::new(Rec { refuse: Some(1500), ..Default::default() });
        let steps = vec![MacroStep::SetFx { enabled: true }, MacroStep::PlayClip { clip_id: "c_1".into() }];
        assert!(needs_admission(&steps));
        let out = run_macro(rec.clone(), Arc::new(steps), MacroCancel::new().token(), StartedClips::default()).await;
        assert_eq!(out, MacroOutcome::RateLimited(1500));
        assert_eq!(rec.names(), vec!["limited 1500"]);
    }

    #[tokio::test(start_paused = true)]
    async fn steps_without_plays_skip_admission() {
        let rec = Arc::new(Rec { refuse: Some(1500), ..Default::default() });
        let steps = vec![MacroStep::ToggleFx, MacroStep::ToggleMicMute];
        let out = run_macro(rec.clone(), Arc::new(steps), MacroCancel::new().token(), StartedClips::default()).await;
        assert_eq!(out, MacroOutcome::Completed);
        assert_eq!(rec.names().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_during_wait_stops_macro() {
        let rec = Arc::new(Rec::default());
        let cancel = Arc::new(MacroCancel::new());
        let steps = Arc::new(vec![
            MacroStep::PlayClip { clip_id: "a".into() },
            MacroStep::Wait { ms: 10_000 },
            MacroStep::PlayClip { clip_id: "b".into() },
        ]);
        let task = tokio::spawn(run_macro(rec.clone(), steps, cancel.token(), StartedClips::default()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel_all();
        let out = task.await.unwrap_or(MacroOutcome::Completed);
        assert_eq!(out, MacroOutcome::Cancelled);
        assert_eq!(rec.names(), vec!["play a false"]);
    }

    #[tokio::test(start_paused = true)]
    async fn token_taken_after_cancel_is_fresh() {
        let cancel = MacroCancel::new();
        let old = cancel.token();
        cancel.cancel_all();
        assert!(old.is_cancelled());
        let fresh = cancel.token();
        assert!(!fresh.is_cancelled());
        let rec = Arc::new(Rec::default());
        let out = run_macro(rec.clone(), Arc::new(vec![MacroStep::ToggleFx]), old, StartedClips::default()).await;
        assert_eq!(out, MacroOutcome::Cancelled);
        assert!(rec.names().is_empty());
    }

    #[test]
    fn played_ids() {
        assert_eq!(played_clip_ids(&all_steps()), vec!["c_1".to_string()]);
        assert!(has_play_steps(&[MacroStep::PlayRandom { collection_id: "col_1".into() }]));
        assert!(!has_play_steps(&[MacroStep::ToggleFx, MacroStep::Wait { ms: 10 }]));
    }

    #[tokio::test(start_paused = true)]
    async fn random_picks_are_recorded_for_the_release() {
        let rec = Arc::new(Rec::default());
        let started = StartedClips::default();
        let steps = Arc::new(vec![
            MacroStep::PlayRandom { collection_id: "col_1".into() },
            MacroStep::PlayClip { clip_id: "c_1".into() },
            MacroStep::PlayRandom { collection_id: "col_empty".into() },
            MacroStep::PlayRandom { collection_id: "col_2".into() },
        ]);
        let out = run_macro(rec.clone(), steps, MacroCancel::new().token(), started.clone()).await;
        assert_eq!(out, MacroOutcome::Completed);
        assert_eq!(*started.lock(), vec!["col_1_pick".to_string(), "col_2_pick".to_string()]);
    }
}
