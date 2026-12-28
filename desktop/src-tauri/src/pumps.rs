//! Background threads feeding the core: engine events, meters (UI and deck gate state) and the
//! foreground-app watcher that drives automatic profile switching.
//!
//! Each thread holds the core weakly and exits once the core is gone or shutting down.

use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::RecvTimeoutError;
use sounder_engine::EngineEvent;

use crate::app_core::AppCore;
use crate::events::{EV_METERS, emit};

/// Meter period while the window is visible (~20 Hz).
pub const METERS_VISIBLE: Duration = Duration::from_millis(50);
/// Meter period while hidden (only the deck's gate indicator needs it).
pub const METERS_HIDDEN: Duration = Duration::from_millis(250);
/// Foreground-app polling period.
pub const FOREGROUND_POLL: Duration = Duration::from_secs(1);
/// How often the event pump checks for shutdown while idle.
const EVENT_POLL: Duration = Duration::from_millis(500);

fn alive(core: &Weak<AppCore>) -> Option<Arc<AppCore>> {
    core.upgrade().filter(|c| !c.is_shutting_down())
}

/// Dispatch one engine event to the core.
pub fn dispatch_engine_event(core: &AppCore, event: EngineEvent) {
    match event {
        EngineEvent::Playback(ev) => core.on_playback_event(ev),
        EngineEvent::Status(status) => core.on_engine_status(status),
        EngineEvent::ClipsActive(active) => core.on_clips_active(active),
        EngineEvent::DevicesChanged => core.on_devices_changed(),
    }
}

/// One meter tick: emit meters when visible and track the gate for the deck. Returns the
/// delay before the next tick.
pub fn meter_tick(core: &AppCore) -> Duration {
    let meters = core.engine().meters();
    if core.set_gate_open(meters.gate_open) {
        core.push_deck_state();
    }
    if core.sink().window_visible() {
        emit(&**core.sink(), EV_METERS, &meters);
        METERS_VISIBLE
    } else {
        METERS_HIDDEN
    }
}

fn spawn_named(name: &str, f: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    match std::thread::Builder::new().name(name.to_string()).spawn(f) {
        Ok(handle) => Some(handle),
        Err(e) => {
            tracing::error!("could not start the {name} thread: {e}");
            None
        }
    }
}

/// Start the pumps. Threads detach; they stop on their own at shutdown.
pub fn spawn_pumps(core: &Arc<AppCore>) -> Vec<JoinHandle<()>> {
    let mut handles = Vec::new();

    let events = core.engine().events();
    let weak = Arc::downgrade(core);
    handles.extend(spawn_named("sounder-engine-events", move || {
        loop {
            match events.recv_timeout(EVENT_POLL) {
                Ok(event) => {
                    let Some(core) = alive(&weak) else { break };
                    dispatch_engine_event(&core, event);
                }
                Err(RecvTimeoutError::Timeout) => {
                    if alive(&weak).is_none() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }));

    let weak = Arc::downgrade(core);
    handles.extend(spawn_named("sounder-meters", move || {
        while let Some(core) = alive(&weak) {
            let delay = meter_tick(&core);
            drop(core);
            std::thread::sleep(delay);
        }
    }));

    let weak = Arc::downgrade(core);
    handles.extend(spawn_named("sounder-foreground", move || {
        while let Some(core) = alive(&weak) {
            let foreground = core.platform().foreground_process();
            core.evaluate_profile(foreground);
            drop(core);
            std::thread::sleep(FOREGROUND_POLL);
        }
    }));

    handles
}
