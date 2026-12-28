//! CLI-проверка живой транскрипции: кормит WAV в `asr::Live` кусками как микрофон.
//!
//! `cargo run --bin live_cli -- testdata/ru.wav [язык]`

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use dictaphone::app::{Inbox, Msg};
use dictaphone::asr::Live;
use dictaphone::store;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(file) = args.first() else {
        eprintln!("usage: live_cli <16k-wav> [ru|en|uk]");
        std::process::exit(2);
    };
    let lang = args.get(1).cloned().unwrap_or_else(|| "ru".to_string());
    let rate: u32 = args
        .get(2)
        .and_then(|r| r.parse().ok())
        .unwrap_or(16_000);
    let samples = match store::read_wav(&PathBuf::from(file)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("wav error: {e}");
            std::process::exit(1);
        }
    };
    println!("audio: {:.1} s (rate {rate})", samples.len() as f32 / rate as f32);
    let inbox = Inbox::new();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let live = Live::start(lang, rate, "rec".into(), inbox.clone()).expect("live start");
    let mut live = live;
    let t0 = Instant::now();

    // Печатаем сообщения в отдельном потоке.
    let printer = std::thread::spawn(move || {
        let mut last = String::new();
        loop {
            for msg in inbox.take() {
                match msg {
                    Msg::Live { text, .. } => {
                        if text != last {
                            println!("[{:>5.2}s] live: {}", t0.elapsed().as_secs_f32(), text);
                            last = text;
                        }
                    }
                    Msg::LiveFinal { transcript, .. } => {
                        println!("FINAL: {:?}", transcript.map(|t| t.text));
                        let _ = done_tx.send(());
                        return;
                    }
                    Msg::LiveFailed(e) => {
                        println!("FAILED: {e}");
                        let _ = done_tx.send(());
                        return;
                    }
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });

    // Имитация микрофона: куски по 80 мс реального времени.
    let chunk = (rate / 125) as usize; // 80 ms исходных сэмплов
    for c in samples.chunks(chunk) {
        live.push_raw(c);
        std::thread::sleep(Duration::from_millis(20)); // быстрее реального времени (0.25x), чтобы не ждать 20 с
    }
    drop(live);
    match done_rx.recv_timeout(Duration::from_secs(60)) {
        Ok(()) => {}
        Err(_) => println!("timeout waiting for LiveFinal"),
    }
    let _ = printer.join();
    println!("total {:.2} s", t0.elapsed().as_secs_f32());
}