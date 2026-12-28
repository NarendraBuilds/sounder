//! cpal stream construction: format negotiation (prefer 48 kHz float, fall back to whatever the
//! device offers), sample-format dispatch and the three real-time callbacks.
//!
//! * **master** (output): pulls engine blocks from a [`BlockSource`]; converts 48 kHz → device
//!   rate with a fixed-ratio [`Interpolator`], writes mono to the first two channels.
//! * **capture** (input): down-mixes to mono and pushes into a ring read by the master.
//! * **monitor** (output, when separate from the master): pulls the monitor ring through a
//!   [`DriftResampler`] (independent device clock).
//!
//! Every callback is allocation- and lock-free and registers its thread with MMCSS once.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    BufferSize, Device, FromSample, I24, Sample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedBufferSize,
    SupportedStreamConfig, SupportedStreamConfigRange, U24,
};
use rtrb::{Consumer, Producer, RingBuffer};
use sounder_model::ENGINE_SAMPLE_RATE;
use sounder_platform::thread::{ProAudioGuard, boost_current_thread_pro_audio};

use super::health::StreamHealth;
use super::source::{AttachPort, BlockSource, MonitorTap, Role};
use crate::core::CoreCell;
use crate::resampler::{ArrivalClock, DriftResampler, Interpolator};

/// How long cpal may take to open a stream.
const BUILD_TIMEOUT: Duration = Duration::from_secs(3);
/// Capture ring length, seconds of audio at the device rate.
const CAPTURE_RING_S: u32 = 2;
/// Monitor ring length, engine samples (0.5 s).
const MONITOR_RING: usize = ENGINE_SAMPLE_RATE as usize / 2;
/// Monitor resampler processing chunk (scratch size), frames.
const MONITOR_CHUNK: usize = 256;
/// Longest accepted `buffer_ms`.
const MAX_BUFFER_MS: u32 = 200;

/// Monomorphise a stream builder for the negotiated sample format.
macro_rules! dispatch {
    ($format:expr, $f:ident, $($arg:expr),* $(,)?) => {
        match $format {
            SampleFormat::F32 => $f::<f32>($($arg),*),
            SampleFormat::I16 => $f::<i16>($($arg),*),
            SampleFormat::I32 => $f::<i32>($($arg),*),
            SampleFormat::I24 => $f::<I24>($($arg),*),
            SampleFormat::F64 => $f::<f64>($($arg),*),
            SampleFormat::U16 => $f::<u16>($($arg),*),
            SampleFormat::U8 => $f::<u8>($($arg),*),
            SampleFormat::I8 => $f::<i8>($($arg),*),
            SampleFormat::U24 => $f::<U24>($($arg),*),
            SampleFormat::U32 => $f::<u32>($($arg),*),
            SampleFormat::I64 => $f::<i64>($($arg),*),
            SampleFormat::U64 => $f::<u64>($($arg),*),
            other => Err(format!("unsupported sample format {other:?}")),
        }
    };
}

/// Stream direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dir {
    Input,
    Output,
}

/// A playing stream plus what was negotiated.
pub(crate) struct OpenedStream<X> {
    /// The cpal stream (dropping it stops the device).
    pub(crate) stream: Stream,
    /// Heartbeat / failure record fed by the stream's callbacks.
    pub(crate) health: Arc<StreamHealth>,
    /// Device sample rate.
    pub(crate) rate: u32,
    /// Device channel count.
    pub(crate) channels: u16,
    /// Frames per callback (best estimate).
    pub(crate) frames: u32,
    /// Device sample format.
    pub(crate) format: SampleFormat,
    /// Direction-specific handle (attach ring, capture ring, monitor feed).
    pub(crate) extra: X,
}

/// The engine side of a capture stream.
pub(crate) struct CaptureFeed {
    /// Mono mic samples at the device rate.
    pub(crate) ring: Consumer<f32>,
    /// Stamped by the capture callback after every push.
    pub(crate) arrival: Arc<ArrivalClock>,
}

/// The engine side of a monitor stream.
pub(crate) struct MonitorFeed {
    /// Engine-rate mono samples for the monitor (hand to the master as `Attach::Monitor`).
    pub(crate) tap: MonitorTap,
    /// Ring fill (engine samples) the monitor resampler holds; adjustable while running.
    pub(crate) target: Arc<AtomicU32>,
}

/// Open the master output: the device clock that runs the engine.
pub(crate) fn open_master(
    device: &Device,
    buffer_ms: u32,
    core: &Arc<CoreCell>,
    block: usize,
    role: Role,
) -> Result<OpenedStream<AttachPort>, String> {
    open_stream(device, Dir::Output, buffer_ms, |config, format, health| {
        let (src, attach) = BlockSource::new(Arc::clone(core), block, role);
        let stream = dispatch!(format, master_stream, device, config, src, health)?;
        Ok((stream, attach))
    })
}

/// Open the microphone. The returned feed yields mono samples at the device rate.
pub(crate) fn open_capture(device: &Device, buffer_ms: u32) -> Result<OpenedStream<CaptureFeed>, String> {
    open_stream(device, Dir::Input, buffer_ms, |config, format, health| {
        let capacity = (config.sample_rate.max(8_000) * CAPTURE_RING_S) as usize;
        let (tx, rx) = RingBuffer::new(capacity);
        let arrival = ArrivalClock::shared(config.sample_rate);
        let stream = dispatch!(format, capture_stream, device, config, tx, Arc::clone(&arrival), health)?;
        Ok((stream, CaptureFeed { ring: rx, arrival }))
    })
}

/// Open a separate monitor output fed from the master through a ring.
pub(crate) fn open_monitor(device: &Device, buffer_ms: u32, block: usize) -> Result<OpenedStream<MonitorFeed>, String> {
    open_stream(device, Dir::Output, buffer_ms, |config, format, health| {
        let (tx, rx) = RingBuffer::new(MONITOR_RING);
        let guess = match config.buffer_size {
            BufferSize::Fixed(n) => n as usize,
            BufferSize::Default => config.sample_rate as usize / 100,
        };
        let initial = monitor_target(block, guess, config.sample_rate);
        // `block` stands in for the master burst until the session knows it.
        let target = Arc::new(AtomicU32::new(initial as u32));
        let arrival = ArrivalClock::shared(ENGINE_SAMPLE_RATE);
        let rs = DriftResampler::new(ENGINE_SAMPLE_RATE, config.sample_rate, initial).with_arrival(Arc::clone(&arrival));
        let stream = dispatch!(format, monitor_stream, device, config, rx, rs, Arc::clone(&target), health)?;
        Ok((stream, MonitorFeed { tap: MonitorTap { ring: tx, arrival }, target }))
    })
}

/// Monitor ring fill to hold, engine samples: one monitor callback's worth, half a master burst
/// of jitter margin and 2 ms. (The fill is measured net of the master's undelivered burst, see
/// [`ArrivalClock`], so no whole master burst is needed.)
pub(crate) fn monitor_target(master_burst: usize, monitor_frames: usize, monitor_rate: u32) -> usize {
    let monitor_engine = monitor_frames as u64 * u64::from(ENGINE_SAMPLE_RATE) / u64::from(monitor_rate.max(1));
    monitor_engine as usize + master_burst / 2 + ENGINE_SAMPLE_RATE as usize / 500
}

/// Capture ring fill to hold, capture samples: one master burst's worth, half a capture burst
/// of jitter margin and 2 ms (measured net of the capture's undelivered burst).
pub(crate) fn capture_target(capture_frames: usize, capture_rate: u32, master_burst: usize) -> usize {
    let master_in = master_burst as u64 * u64::from(capture_rate) / u64::from(ENGINE_SAMPLE_RATE);
    master_in as usize + capture_frames / 2 + capture_rate as usize / 500
}

/// Engine samples the master pulls per device callback (whole blocks).
pub(crate) fn master_burst(frames: u32, rate: u32, block: usize) -> usize {
    let block = block.max(1) as u64;
    let engine = u64::from(frames) * u64::from(ENGINE_SAMPLE_RATE) / u64::from(rate.max(1));
    (engine.div_ceil(block).max(1) * block) as usize
}

/// Rank of a sample format (lower is preferred); `None` = not usable (DSD).
fn format_rank(format: SampleFormat) -> Option<u8> {
    Some(match format {
        SampleFormat::F32 => 0,
        SampleFormat::I16 => 1,
        SampleFormat::I32 => 2,
        SampleFormat::I24 => 3,
        SampleFormat::F64 => 4,
        SampleFormat::U16 => 5,
        SampleFormat::U8 => 6,
        SampleFormat::I8 => 7,
        SampleFormat::U24 => 8,
        SampleFormat::U32 => 9,
        SampleFormat::I64 => 10,
        SampleFormat::U64 => 11,
        _ => return None,
    })
}

/// Configurations to try, best first: 48 kHz with the default channel count and the best
/// format, the device default, then other 48 kHz layouts.
fn candidates(default: Option<SupportedStreamConfig>, ranges: &[SupportedStreamConfigRange]) -> Vec<SupportedStreamConfig> {
    let default_channels = default.map(|d| d.channels());
    let mut at_engine_rate: Vec<SupportedStreamConfig> = ranges
        .iter()
        .filter(|r| r.channels() > 0 && format_rank(r.sample_format()).is_some())
        .filter_map(|r| r.try_with_sample_rate(ENGINE_SAMPLE_RATE))
        .collect();
    at_engine_rate.sort_by_key(|c| (Some(c.channels()) != default_channels, format_rank(c.sample_format()), c.channels()));
    let mut out = Vec::with_capacity(4);
    let mut push = |c: SupportedStreamConfig| {
        let usable = c.channels() > 0 && c.sample_rate() > 0 && format_rank(c.sample_format()).is_some();
        if usable && !out.iter().any(|o: &SupportedStreamConfig| same_layout(o, &c)) && out.len() < 4 {
            out.push(c);
        }
    };
    let mut rest = at_engine_rate.into_iter();
    if let Some(best) = rest.next() {
        push(best);
    }
    if let Some(d) = default {
        push(d);
    }
    rest.for_each(&mut push);
    out
}

fn same_layout(a: &SupportedStreamConfig, b: &SupportedStreamConfig) -> bool {
    a.channels() == b.channels() && a.sample_rate() == b.sample_rate() && a.sample_format() == b.sample_format()
}

/// Requested device buffer for `buffer_ms`, clamped to the device range when known.
fn buffer_frames(buffer_ms: u32, rate: u32, range: &SupportedBufferSize) -> u32 {
    let ms = u64::from(buffer_ms.clamp(1, MAX_BUFFER_MS));
    let want = (ms * u64::from(rate) / 1000).max(16) as u32;
    match *range {
        SupportedBufferSize::Range { min, max } if max >= min && max > 0 => want.clamp(min, max),
        _ => want,
    }
}

fn default_config(device: &Device, dir: Dir) -> Result<SupportedStreamConfig, cpal::Error> {
    match dir {
        Dir::Input => device.default_input_config(),
        Dir::Output => device.default_output_config(),
    }
}

fn config_ranges(device: &Device, dir: Dir) -> Vec<SupportedStreamConfigRange> {
    match dir {
        Dir::Input => device.supported_input_configs().map(|it| it.collect()).unwrap_or_default(),
        Dir::Output => device.supported_output_configs().map(|it| it.collect()).unwrap_or_default(),
    }
}

/// Try the candidate configurations (fixed buffer first, then the device default buffer) until
/// one builds and plays.
fn open_stream<X>(
    device: &Device,
    dir: Dir,
    buffer_ms: u32,
    mut build: impl FnMut(StreamConfig, SampleFormat, Arc<StreamHealth>) -> Result<(Stream, X), String>,
) -> Result<OpenedStream<X>, String> {
    let default = default_config(device, dir);
    let ranges = config_ranges(device, dir);
    let list = candidates(default.as_ref().ok().copied(), &ranges);
    if list.is_empty() {
        return Err(match default {
            Err(e) => e.to_string(),
            Ok(_) => "no usable stream format".to_owned(),
        });
    }
    let mut last_err = String::from("no usable stream format");
    for cand in list {
        let fixed = buffer_frames(buffer_ms, cand.sample_rate(), cand.buffer_size());
        for size in [BufferSize::Fixed(fixed), BufferSize::Default] {
            let config = StreamConfig { channels: cand.channels(), sample_rate: cand.sample_rate(), buffer_size: size };
            let health = Arc::new(StreamHealth::default());
            match build(config, cand.sample_format(), Arc::clone(&health)) {
                Ok((stream, extra)) => {
                    if let Err(e) = stream.play() {
                        last_err = e.to_string();
                        continue;
                    }
                    let requested = match size {
                        BufferSize::Fixed(n) => n,
                        BufferSize::Default => cand.sample_rate() / 100,
                    };
                    let frames = stream.buffer_size().ok().filter(|&n| n > 0).unwrap_or(requested);
                    tracing::debug!(
                        ?dir,
                        rate = cand.sample_rate(),
                        channels = cand.channels(),
                        format = ?cand.sample_format(),
                        frames,
                        "stream opened"
                    );
                    return Ok(OpenedStream {
                        stream,
                        health,
                        rate: cand.sample_rate(),
                        channels: cand.channels(),
                        frames,
                        format: cand.sample_format(),
                        extra,
                    });
                }
                Err(e) => {
                    tracing::debug!(?dir, ?config, error = %e, "stream config rejected");
                    last_err = e;
                }
            }
        }
    }
    Err(last_err)
}

/// Registers the calling audio thread with MMCSS on first use.
struct Boost(Option<Option<ProAudioGuard>>);

impl Boost {
    #[inline]
    fn ensure(&mut self) {
        if self.0.is_none() {
            self.0 = Some(boost_current_thread_pro_audio());
        }
    }
}

fn master_stream<T>(device: &Device, config: StreamConfig, mut src: BlockSource, health: Arc<StreamHealth>) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = usize::from(config.channels.max(1));
    let step = f64::from(ENGINE_SAMPLE_RATE) / f64::from(config.sample_rate.max(1));
    let convert = config.sample_rate != ENGINE_SAMPLE_RATE;
    let mut interp = Interpolator::new();
    let mut boost = Boost(None);
    let beat = Arc::clone(&health);
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                boost.ensure();
                beat.beat();
                for frame in data.chunks_mut(channels) {
                    let s = if convert { interp.next(step, || src.next_sample()) } else { src.next_sample() };
                    let v = T::from_sample(s.clamp(-1.0, 1.0));
                    for (i, out) in frame.iter_mut().enumerate() {
                        *out = if i < 2 { v } else { T::EQUILIBRIUM };
                    }
                }
            },
            move |err: cpal::Error| health.report(err.kind()),
            Some(BUILD_TIMEOUT),
        )
        .map_err(|e| e.to_string())
}

fn capture_stream<T>(
    device: &Device,
    config: StreamConfig,
    mut ring: Producer<f32>,
    arrival: Arc<ArrivalClock>,
    health: Arc<StreamHealth>,
) -> Result<Stream, String>
where
    T: SizedSample + Send + 'static,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let scale = 1.0 / channels as f32;
    let mut boost = Boost(None);
    let mut was_full = false;
    let beat = Arc::clone(&health);
    device
        .build_input_stream::<T, _, _>(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                boost.ensure();
                beat.beat();
                let frames = data.len() / channels;
                let n = frames.min(ring.slots());
                let full = n < frames;
                if full && !was_full {
                    beat.add_xrun();
                }
                was_full = full;
                if n > 0
                    && let Ok(chunk) = ring.write_chunk_uninit(n)
                {
                    let mono = data.chunks_exact(channels).map(|f| f.iter().map(|&s| f32::from_sample(s)).sum::<f32>() * scale);
                    chunk.fill_from_iter(mono);
                    arrival.note_push(n);
                }
            },
            move |err: cpal::Error| health.report(err.kind()),
            Some(BUILD_TIMEOUT),
        )
        .map_err(|e| e.to_string())
}

fn monitor_stream<T>(
    device: &Device,
    config: StreamConfig,
    mut ring: Consumer<f32>,
    mut rs: DriftResampler,
    target: Arc<AtomicU32>,
    health: Arc<StreamHealth>,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = usize::from(config.channels.max(1));
    let mut scratch = [0.0f32; MONITOR_CHUNK];
    let mut boost = Boost(None);
    let beat = Arc::clone(&health);
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                boost.ensure();
                beat.beat();
                let want = target.load(Ordering::Relaxed) as usize;
                if want > 0 && want != rs.target_fill() {
                    rs.set_target_fill(want);
                }
                for frames in data.chunks_mut(MONITOR_CHUNK * channels) {
                    let n = frames.len() / channels;
                    let buf = &mut scratch[..n];
                    let before = rs.xruns();
                    rs.process(&mut ring, buf);
                    if rs.xruns() != before {
                        beat.add_xrun();
                    }
                    for (frame, &s) in frames.chunks_mut(channels).zip(buf.iter()) {
                        let v = T::from_sample(s.clamp(-1.0, 1.0));
                        for (i, out) in frame.iter_mut().enumerate() {
                            *out = if i < 2 { v } else { T::EQUILIBRIUM };
                        }
                    }
                }
            },
            move |err: cpal::Error| health.report(err.kind()),
            Some(BUILD_TIMEOUT),
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(ch: u16, lo: u32, hi: u32, f: SampleFormat) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(ch, lo, hi, SupportedBufferSize::Range { min: 64, max: 4096 }, f)
    }

    #[test]
    fn prefers_48k_float_with_default_channels() {
        let default = SupportedStreamConfig::new(2, 44_100, SupportedBufferSize::Unknown, SampleFormat::I16);
        let ranges = [
            range(1, 8_000, 96_000, SampleFormat::F32),
            range(2, 8_000, 96_000, SampleFormat::I16),
            range(2, 8_000, 96_000, SampleFormat::F32),
            range(2, 8_000, 96_000, SampleFormat::DsdU8),
        ];
        let c = candidates(Some(default), &ranges);
        assert_eq!((c[0].channels(), c[0].sample_rate(), c[0].sample_format()), (2, 48_000, SampleFormat::F32));
        assert_eq!(c[1], default, "device default is the first fallback");
        assert!(c.iter().all(|x| format_rank(x.sample_format()).is_some()));
        assert!(c.len() <= 4);
    }

    #[test]
    fn falls_back_to_default_when_48k_is_unsupported() {
        let default = SupportedStreamConfig::new(2, 44_100, SupportedBufferSize::Unknown, SampleFormat::F32);
        let c = candidates(Some(default), &[range(2, 44_100, 44_100, SampleFormat::F32)]);
        assert_eq!(c, vec![default]);
        assert!(candidates(None, &[]).is_empty());
    }

    #[test]
    fn buffer_follows_buffer_ms_within_device_range() {
        assert_eq!(buffer_frames(10, 48_000, &SupportedBufferSize::Unknown), 480);
        assert_eq!(buffer_frames(10, 44_100, &SupportedBufferSize::Range { min: 64, max: 4096 }), 441);
        assert_eq!(buffer_frames(10, 48_000, &SupportedBufferSize::Range { min: 1024, max: 4096 }), 1024);
        assert_eq!(buffer_frames(0, 48_000, &SupportedBufferSize::Unknown), 48, "at least 1 ms");
        assert_eq!(buffer_frames(10_000, 48_000, &SupportedBufferSize::Unknown), 9_600, "capped");
    }

    #[test]
    fn ring_targets() {
        assert_eq!(master_burst(480, 48_000, 480), 480);
        assert_eq!(master_burst(441, 44_100, 480), 480);
        assert_eq!(master_burst(1024, 48_000, 480), 1440);
        assert_eq!(capture_target(480, 48_000, 480), 480 + 240 + 96);
        assert_eq!(capture_target(441, 44_100, 1440), 1323 + 220 + 88);
        assert_eq!(monitor_target(480, 441, 44_100), 480 + 240 + 96);
    }
}
