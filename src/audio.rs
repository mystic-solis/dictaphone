//! Аудио: декодирование файлов (symphonia), ресемплинг в 16 кГц, запись с микрофона и
//! воспроизведение через CPAL.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use crate::store::SAMPLE_RATE;

// ---------------------------------------------------------------------------
// Ресемплинг
// ---------------------------------------------------------------------------

/// Преобразовать частоту дискретизации (оконная sinc-интерполяция, 32 отсчёта).
pub fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if input.is_empty() || from == 0 || to == 0 {
        return Vec::new();
    }
    if from == to {
        return input.to_vec();
    }
    let ratio = to as f64 / from as f64;
    let out_len = ((input.len() as f64) * ratio).round() as usize;
    let step = from as f64 / to as f64;
    let cutoff = ratio.min(1.0) * 0.95;
    const HALF: i32 = 16;
    let mut out = Vec::with_capacity(out_len);
    for n in 0..out_len {
        let center = n as f64 * step;
        let first = (center.floor() as i32) - HALF + 1;
        let mut acc = 0.0f64;
        for k in 0..(HALF * 2) {
            let idx = first + k;
            if idx < 0 || idx as usize >= input.len() {
                continue;
            }
            let x = center - idx as f64;
            let ax = x.abs();
            if ax >= HALF as f64 {
                continue;
            }
            let px = std::f64::consts::PI * x;
            let sinc = if ax < 1e-9 { 1.0 } else { px.sin() / px };
            let w = 0.42
                + 0.5 * (std::f64::consts::PI * x / HALF as f64).cos()
                + 0.08 * (2.0 * std::f64::consts::PI * x / HALF as f64).cos();
            acc += input[idx as usize] as f64 * sinc * cutoff * w;
        }
        out.push(acc.clamp(-1.0, 1.0) as f32);
    }
    out
}

// ---------------------------------------------------------------------------
// Декодирование файлов (symphonia)
// ---------------------------------------------------------------------------

/// Реестр кодеков Symphonia + чистый Rust-декодер Opus (symphonia-opus).
fn codec_registry() -> &'static CodecRegistry {
    static REG: std::sync::OnceLock<CodecRegistry> = std::sync::OnceLock::new();
    REG.get_or_init(|| {
        let mut reg = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut reg);
        reg.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(Tier::Fallback);
        reg
    })
}

/// Декодировать поток из памяти (например, файл из SAF на Android).
pub fn decode_bytes(bytes: Vec<u8>, ext: Option<&str>) -> Result<(Vec<f32>, u32), String> {
    let mss = MediaSourceStream::new(
        Box::new(std::io::Cursor::new(bytes)),
        Default::default(),
    );
    decode_mss(mss, ext)
}

/// Декодировать аудиофайл в моно f32 и вернуть (сэмплы, частота исходника).
pub fn decode_file(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let file = File::open(path).map_err(|e| format!("не удалось открыть файл: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    decode_mss(mss, path.extension().and_then(|e| e.to_str()))
}

fn decode_mss(
    mss: MediaSourceStream<'static>,
    ext: Option<&str>,
) -> Result<(Vec<f32>, u32), String> {
    let mut hint = Hint::new();
    if let Some(ext) = ext {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("не удалось распознать формат: {e}"))?;

    let (track_id, params) = {
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.as_ref().and_then(|p| p.audio()).is_some())
            .ok_or("в файле нет аудиодорожки")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or("в файле нет аудиодорожки")?
            .clone();
        (track.id, params)
    };
    let mut sample_rate = params.sample_rate.unwrap_or(0);
    let mut decoder = codec_registry()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| format!("кодек не поддерживается: {e}"))?;

    let mut out: Vec<f32> = Vec::new();
    let mut inter: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(SymError::IoError(_)) => break,
            Err(e) => return Err(format!("ошибка чтения файла: {e}")),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = buf.spec();
                if sample_rate == 0 {
                    sample_rate = spec.rate();
                }
                let ch = spec.channels().count().max(1);
                let n = buf.samples_interleaved();
                if n == 0 {
                    continue;
                }
                inter.clear();
                inter.resize(n, 0.0f32);
                buf.copy_to_slice_interleaved(&mut inter);
                if ch == 1 {
                    out.extend_from_slice(&inter);
                } else {
                    for frame in inter.chunks(ch) {
                        out.push(frame.iter().sum::<f32>() / ch as f32);
                    }
                }
            }
            // битый пакет — пропускаем, остальное декодируем
            Err(SymError::DecodeError(_)) => continue,
            Err(SymError::IoError(_)) => break,
            Err(e) => return Err(format!("ошибка декодирования: {e}")),
        }
    }
    if sample_rate == 0 {
        return Err("не удалось определить частоту дискретизации".into());
    }
    Ok((out, sample_rate))
}

/// Декодировать файл и сразу привести к 16 кГц.
pub fn decode_to_16k(path: &Path) -> Result<Vec<f32>, String> {
    let (samples, rate) = decode_file(path)?;
    if samples.is_empty() {
        return Err("файл не содержит аудио".into());
    }
    Ok(resample(&samples, rate, SAMPLE_RATE))
}

/// Декодировать байты файла и привести к 16 кГц.
pub fn decode_bytes_to_16k(bytes: Vec<u8>, ext: Option<&str>) -> Result<Vec<f32>, String> {
    let (samples, rate) = decode_bytes(bytes, ext)?;
    if samples.is_empty() {
        return Err("файл не содержит аудио".into());
    }
    Ok(resample(&samples, rate, SAMPLE_RATE))
}

/// Поддерживаемое расширение аудиофайла (нижний регистр)?
pub fn is_audio_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "wav" | "mp3" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aiff"
    )
}

// ---------------------------------------------------------------------------
// Запись с микрофона
// ---------------------------------------------------------------------------

/// Три полосы (bass/mid/high) из времени-доменного сигнала: три lowpass-состояния,
/// разностные сигналы → RMS с экспоненциальным сглаживанием. Дёшево и устойчиво.
pub struct BandTracker {
    k150: f32,
    k2000: f32,
    lp150: f32,
    lp2000: f32,
    e: [f32; 3],
}

impl BandTracker {
    pub fn new(rate: u32) -> Self {
        let r = rate.max(8000) as f32;
        let k = |fc: f32| 1.0 - (-std::f32::consts::TAU * fc / r).exp();
        Self {
            k150: k(150.0),
            k2000: k(2000.0),
            lp150: 0.0,
            lp2000: 0.0,
            e: [0.0; 3],
        }
    }

    /// Скормить моно-сэмплы; вернуть сглаженные (bass, mid, high) в 0..1.
    pub fn push(&mut self, mono: &[f32]) -> [f32; 3] {
        let mut b = 0.0f32;
        let mut m = 0.0f32;
        let mut h = 0.0f32;
        for &x in mono {
            self.lp150 += (x - self.lp150) * self.k150;
            self.lp2000 += (x - self.lp2000) * self.k2000;
            let low = self.lp150;
            let mid = self.lp2000 - self.lp150;
            let high = x - self.lp2000;
            b += low * low;
            m += mid * mid;
            h += high * high;
        }
        let n = mono.len().max(1) as f32;
        // RMS → сжатие корнем: тихая речь уже заметна, громкая — почти 1
        let raw = [
            ((b / n) * 12.0).min(1.0).sqrt(),
            ((m / n) * 22.0).min(1.0).sqrt(),
            ((h / n) * 40.0).min(1.0).sqrt(),
        ];
        // атака быстрее затухания, чтобы волны плавно поднимались и оседали
        for i in 0..3 {
            let v = raw[i].clamp(0.0, 1.0);
            let k = if v > self.e[i] { 0.35 } else { 0.06 };
            self.e[i] += (v - self.e[i]) * k;
        }
        self.e
    }
}

/// Активная запись с микрофона. Поток захвата создаётся в `start`.
pub struct Recorder {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f32>>>,
    peak: Arc<AtomicU32>,
    bands: Arc<Mutex<[f32; 3]>>,
    error: Arc<Mutex<Option<String>>>,
    started: Instant,
    rate: u32,
    thread: Option<JoinHandle<()>>,
    /// Сколько сырых сэмплов уже отдано через `take_new_raw`.
    cursor: usize,
    /// Пауза записи (сэмплы и время не идут).
    paused: Arc<AtomicBool>,
    pause_meta: Arc<Mutex<(Duration, Option<Instant>)>>,
}

impl Recorder {
    /// Открыть микрофон по умолчанию и начать запись.
    pub fn start() -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let pause_meta = Arc::new(Mutex::new((Duration::ZERO, None::<Instant>)));
        let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let peak = Arc::new(AtomicU32::new(0));
        let bands = Arc::new(Mutex::new([0.0f32; 3]));
        let error = Arc::new(Mutex::new(None::<String>));
        let (tx, rx) = mpsc::sync_channel::<Result<u32, String>>(1);

        let thread = {
            let stop = stop.clone();
            let paused = paused.clone();
            let samples = samples.clone();
            let peak = peak.clone();
            let bands = bands.clone();
            let error = error.clone();
            std::thread::Builder::new()
                .name("dictaphone-record".into())
                .spawn(move || {
                    let host = cpal::default_host();
                    let Some(device) = host.default_input_device() else {
                        let _ = tx.send(Err("микрофон не найден".into()));
                        return;
                    };
                    let supported = match device.default_input_config() {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx.send(Err(format!("микрофон недоступен: {e}")));
                            return;
                        }
                    };
                    let format = supported.sample_format();
                    let config: StreamConfig = supported.config();
                    let channels = config.channels as usize;
                    let rate = config.sample_rate.0;
                    let mk_err = |sink: Arc<Mutex<Option<String>>>| {
                        move |e: cpal::StreamError| {
                            if let Ok(mut slot) = sink.lock() {
                                *slot = Some(e.to_string());
                            }
                        }
                    };
                    let bands_lock = bands.clone();
                    let on_data = move |mono: &[f32], peak: &Arc<AtomicU32>, bands: [f32; 3]| {
                        if paused.load(Ordering::Relaxed) {
                            peak.store(0.0f32.to_bits(), Ordering::Relaxed);
                            if let Ok(mut b) = bands_lock.lock() {
                                *b = [0.0; 3];
                            }
                            return;
                        }
                        if let Ok(mut buf) = samples.lock() {
                            buf.extend_from_slice(mono);
                        }
                        let p = mono.iter().fold(0.0f32, |a, &s| a.max(s.abs()));
                        peak.store(p.to_bits(), Ordering::Relaxed);
                        if let Ok(mut b) = bands_lock.lock() {
                            *b = bands;
                        }
                    };
                    let ch_count = channels.max(1);
                    let build = match format {
                        SampleFormat::F32 => {
                            let sink_peak = peak.clone();
                            let mut tracker = BandTracker::new(rate);
                            let cb = move |data: &[f32], _: &cpal::InputCallbackInfo| {
                                let mut mono = Vec::with_capacity(data.len() / ch_count);
                                for f in data.chunks(ch_count) {
                                    mono.push(f.iter().sum::<f32>() / ch_count as f32);
                                }
                                let b = tracker.push(&mono);
                                on_data(&mono, &sink_peak, b);
                            };
                            device.build_input_stream(&config, cb, mk_err(error.clone()), None)
                        }
                        SampleFormat::I16 => {
                            let sink_peak = peak.clone();
                            let mut tracker = BandTracker::new(rate);
                            let cb = move |data: &[i16], _: &cpal::InputCallbackInfo| {
                                let mut mono = Vec::with_capacity(data.len() / ch_count);
                                for f in data.chunks(ch_count) {
                                    let v = f.iter().map(|&s| s as f32 / 32768.0).sum::<f32>()
                                        / ch_count as f32;
                                    mono.push(v);
                                }
                                let b = tracker.push(&mono);
                                on_data(&mono, &sink_peak, b);
                            };
                            device.build_input_stream(&config, cb, mk_err(error.clone()), None)
                        }
                        SampleFormat::U16 => {
                            let sink_peak = peak.clone();
                            let mut tracker = BandTracker::new(rate);
                            let cb = move |data: &[u16], _: &cpal::InputCallbackInfo| {
                                let mut mono = Vec::with_capacity(data.len() / ch_count);
                                for f in data.chunks(ch_count) {
                                    let v = f
                                        .iter()
                                        .map(|&s| (s as f32 - 32768.0) / 32768.0)
                                        .sum::<f32>()
                                        / ch_count as f32;
                                    mono.push(v);
                                }
                                let b = tracker.push(&mono);
                                on_data(&mono, &sink_peak, b);
                            };
                            device.build_input_stream(&config, cb, mk_err(error.clone()), None)
                        }
                        other => {
                            let _ = tx.send(Err(format!("формат микрофона не поддерживается: {other}")));
                            return;
                        }
                    };
                    let stream = match build {
                        Ok(s) => s,
                        Err(e) => {
                            let _ = tx.send(Err(format!("не удалось открыть микрофон: {e}")));
                            return;
                        }
                    };
                    if let Err(e) = stream.play() {
                        let _ = tx.send(Err(format!("не удалось запустить запись: {e}")));
                        return;
                    }
                    let _ = tx.send(Ok(rate));
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    drop(stream);
                })
                .map_err(|e| format!("не удалось запустить поток записи: {e}"))?
        };

        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(rate)) => Ok(Recorder {
                stop,
                samples,
                peak,
                bands,
                error,
                started: Instant::now(),
                rate,
                thread: Some(thread),
                cursor: 0,
                paused,
                pause_meta,
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("микрофон не ответил".into()),
        }
    }

    /// Сколько секунд идёт запись (без учёта паузы).
    pub fn elapsed(&self) -> f32 {
        let mut total = self.started.elapsed();
        if let Ok(meta) = self.pause_meta.lock() {
            total = total.saturating_sub(meta.0);
            if let Some(since) = meta.1 {
                total = total.saturating_sub(since.elapsed());
            }
        }
        total.as_secs_f32()
    }

    /// Поставить запись на паузу или продолжить.
    pub fn set_paused(&self, on: bool) {
        let already = self.paused.swap(on, Ordering::Relaxed);
        if already == on {
            return;
        }
        if let Ok(mut meta) = self.pause_meta.lock() {
            if on {
                meta.1 = Some(Instant::now());
            } else if let Some(since) = meta.1.take() {
                meta.0 += since.elapsed();
            }
        }
    }

    /// На паузе ли запись.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Частота дискретизации исходных сэмплов записи.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Сырые сэмплы (частота `rate()`), поступившие с прошлого вызова — для живой транскрипции.
    pub fn take_new_raw(&mut self) -> Vec<f32> {
        let Ok(buf) = self.samples.lock() else {
            return Vec::new();
        };
        if self.cursor >= buf.len() {
            return Vec::new();
        }
        let new = buf[self.cursor..].to_vec();
        self.cursor = buf.len();
        new
    }

    /// Текущие полосы (bass, mid, high) 0..1 — для визуализаций.
    pub fn bands(&self) -> [f32; 3] {
        self.bands.lock().map(|b| *b).unwrap_or([0.0; 3])
    }

    /// Текущий пик сигнала (0..1) и сброс — для индикатора уровня.
    pub fn take_peak(&self) -> f32 {
        let bits = self.peak.swap(0, Ordering::Relaxed);
        f32::from_bits(bits)
    }

    /// Остановить запись и вернуть сэмплы 16 кГц моно.
    pub fn stop(mut self) -> Result<Vec<f32>, String> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if let Ok(err) = self.error.lock()
            && let Some(e) = err.as_ref()
        {
            return Err(format!("ошибка записи: {e}"));
        }
        let raw = {
            let mut guard = self.samples.lock().map_err(|_| "буфер записи недоступен")?;
            std::mem::take(&mut *guard)
        };
        if raw.is_empty() {
            return Err("микрофон не выдал ни одного сэмпла".into());
        }
        Ok(resample(&raw, self.rate, SAMPLE_RATE))
    }
}

// ---------------------------------------------------------------------------
// Воспроизведение
// ---------------------------------------------------------------------------

/// Воспроизведение записи: скорость, перемотка, позиция и волна для UI.
/// Сэмплы хранятся в 16 кГц; выходной callback читает их с линейной интерполяцией
/// и шагом `speed * 16000 / out_rate`, поэтому замедление/ускорение не требует ресемплинга.
pub struct Player {
    stop: Arc<AtomicBool>,
    pos: Arc<AtomicU32>,
    speed: Arc<AtomicU32>,
    playing: Arc<AtomicBool>,
    duration: f32,
    peaks: Vec<f32>,
    pub item_id: String,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// Запустить воспроизведение сэмплов 16 кГц моно (стартует на паузе, `set_playing(true)`).
    pub fn play(samples_16k: Vec<f32>, item_id: String) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let pos = Arc::new(AtomicU32::new(0.0f32.to_bits()));
        let speed = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let playing = Arc::new(AtomicBool::new(false));
        let duration = samples_16k.len() as f32 / SAMPLE_RATE as f32;

        // Волна для плеера: 220 столбиков (максимум |x| на слот, сглаженный).
        const BARS: usize = 220;
        let mut peaks = vec![0.0f32; BARS];
        if !samples_16k.is_empty() {
            let slot = (samples_16k.len() as f32 / BARS as f32).max(1.0);
            for (i, pk) in peaks.iter_mut().enumerate() {
                let lo = (i as f32 * slot) as usize;
                let hi = (((i + 1) as f32 * slot) as usize).min(samples_16k.len());
                let m = samples_16k[lo..hi.max(lo + 1).min(samples_16k.len())]
                    .iter()
                    .fold(0.0f32, |a, &s| a.max(s.abs()));
                *pk = m;
            }
            let mx = peaks.iter().fold(0.0001f32, |a, &p| a.max(p));
            for pk in peaks.iter_mut() {
                *pk = (*pk / mx).sqrt().clamp(0.05, 1.0);
            }
        }

        let (tx, rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let thread = {
            let stop = stop.clone();
            let pos = pos.clone();
            let speed = speed.clone();
            let playing = playing.clone();
            std::thread::Builder::new()
                .name("dictaphone-play".into())
                .spawn(move || {
                    let host = cpal::default_host();
                    let Some(device) = host.default_output_device() else {
                        let _ = tx.send(Err("устройство вывода не найдено".into()));
                        return;
                    };
                    let supported = match device.default_output_config() {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx.send(Err(format!("устройство вывода недоступно: {e}")));
                            return;
                        }
                    };
                    let format = supported.sample_format();
                    let config: StreamConfig = supported.config();
                    let channels = config.channels.max(1) as usize;
                    let out_rate = config.sample_rate.0 as f32;
                    let buf: Vec<f32> = samples_16k;
                    let len = buf.len() as f32;
                    let on_err = move |_e: cpal::StreamError| {};

                    // Один кадр: читаем позицию (сек), интерполируем, сдвигаем на speed*16000/out_rate.
                    let next_sample = {
                        let stop = stop.clone();
                        let pos = pos.clone();
                        let speed = speed.clone();
                        let playing = playing.clone();
                        move || -> f32 {
                            if stop.load(Ordering::Relaxed) || !playing.load(Ordering::Relaxed) {
                                return 0.0;
                            }
                            let p = f32::from_bits(pos.load(Ordering::Relaxed));
                            let sp = f32::from_bits(speed.load(Ordering::Relaxed)).clamp(0.25, 4.0);
                            let step = sp * SAMPLE_RATE as f32 / out_rate;
                            let v = if p < len - 1.0 {
                                let i = p.floor() as usize;
                                let f = p - i as f32;
                                buf[i] * (1.0 - f) + buf[i + 1] * f
                            } else {
                                playing.store(false, Ordering::Relaxed);
                                0.0
                            };
                            let next = p + step;
                            pos.store(if next >= len { len } else { next }.to_bits(), Ordering::Relaxed);
                            v.clamp(-1.0, 1.0)
                        }
                    };

                    let stream = match format {
                        SampleFormat::F32 => {
                            let mut next = next_sample.clone();
                            let cb = move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                                for frame in data.chunks_mut(channels) {
                                    let v = next();
                                    for s in frame.iter_mut() {
                                        *s = v;
                                    }
                                }
                            };
                            device.build_output_stream(&config, cb, on_err, None)
                        }
                        SampleFormat::I16 => {
                            let mut next = next_sample.clone();
                            let cb = move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                                for frame in data.chunks_mut(channels) {
                                    let v = (next().clamp(-1.0, 1.0) * 32767.0) as i16;
                                    for s in frame.iter_mut() {
                                        *s = v;
                                    }
                                }
                            };
                            device.build_output_stream(&config, cb, on_err, None)
                        }
                        SampleFormat::U16 => {
                            let mut next = next_sample.clone();
                            let cb = move |data: &mut [u16], _: &cpal::OutputCallbackInfo| {
                                for frame in data.chunks_mut(channels) {
                                    let v = ((next().clamp(-1.0, 1.0) * 32767.0) as i32 + 32768) as u16;
                                    for s in frame.iter_mut() {
                                        *s = v;
                                    }
                                }
                            };
                            device.build_output_stream(&config, cb, on_err, None)
                        }
                        other => {
                            let _ = tx.send(Err(format!("формат вывода не поддерживается: {other}")));
                            return;
                        }
                    };
                    let stream = match stream {
                        Ok(s) => s,
                        Err(e) => {
                            let _ = tx.send(Err(format!("не удалось открыть вывод: {e}")));
                            return;
                        }
                    };
                    if let Err(e) = stream.play() {
                        let _ = tx.send(Err(format!("не удалось запустить воспроизведение: {e}")));
                        return;
                    }
                    let _ = tx.send(Ok(()));
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    drop(stream);
                })
                .map_err(|e| format!("не удалось запустить поток воспроизведения: {e}"))?
        };

        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(())) => Ok(Player {
                stop,
                pos,
                speed,
                playing,
                duration,
                peaks,
                item_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("устройство вывода не ответило".into()),
        }
    }

    /// Позиция воспроизведения в секундах (внутри `pos` — индекс сэмпла 16 кГц).
    pub fn position(&self) -> f32 {
        (f32::from_bits(self.pos.load(Ordering::Relaxed)) / SAMPLE_RATE as f32)
            .clamp(0.0, self.duration)
    }

    /// Длительность записи в секундах.
    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// Прогресс воспроизведения 0..1.
    pub fn progress(&self) -> f32 {
        if self.duration <= 0.0 {
            return 1.0;
        }
        (self.position() / self.duration).clamp(0.0, 1.0)
    }

    /// Идёт ли воспроизведение.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed) && !self.stop.load(Ordering::Relaxed)
    }

    /// Пауза/продолжить; в конце записи старт с начала.
    pub fn set_playing(&self, on: bool) {
        if on && self.position() >= self.duration - 0.05 {
            self.pos.store(0.0f32.to_bits(), Ordering::Relaxed);
        }
        self.playing.store(on, Ordering::Relaxed);
    }

    /// Переключить воспроизведение/паузу.
    pub fn toggle(&self) {
        self.set_playing(!self.is_playing());
    }

    /// Скорость (0.25..4.0), по умолчанию 1.0.
    pub fn speed(&self) -> f32 {
        f32::from_bits(self.speed.load(Ordering::Relaxed))
    }

    /// Установить скорость (0.5×, 0.75×, 1×, 1.25×, 1.5×, 2× и т.п.).
    pub fn set_speed(&self, f: f32) {
        self.speed.store(f.clamp(0.25, 4.0).to_bits(), Ordering::Relaxed);
    }

    /// Перемотка по доле 0..1.
    pub fn seek_frac(&self, frac: f32) {
        let samples = frac.clamp(0.0, 1.0) * self.duration * SAMPLE_RATE as f32;
        self.pos.store(samples.to_bits(), Ordering::Relaxed);
    }

    /// Перемотка на ±секунды.
    pub fn seek_by(&self, secs: f32) {
        let cur = f32::from_bits(self.pos.load(Ordering::Relaxed));
        let max = self.duration * SAMPLE_RATE as f32;
        let next = (cur + secs * SAMPLE_RATE as f32).clamp(0.0, max);
        self.pos.store(next.to_bits(), Ordering::Relaxed);
    }

    /// Волна (220 столбиков 0..1) для отрисовки плеера.
    pub fn waveform(&self) -> &[f32] {
        &self.peaks
    }

    /// Остановить воспроизведение.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Расширения файлов, которые принимаем для импорта.
pub fn is_audio_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "wav" | "mp3" | "flac" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "aiff" | "aif" | "mkv" | "webm" | "mp4"
    )
}